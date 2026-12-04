#include "wifi_sync.h"

#include <Arduino.h>
#include <DNSServer.h>
#include <ESPmDNS.h>
#include <WebServer.h>
#include <WiFi.h>

#include "config.h"
#include "portal_page.h"
#include "settings.h"
#include "storage.h"

namespace wifisync {
namespace {

const IPAddress AP_IP(192, 168, 4, 1);
constexpr size_t MAX_CLIENTS = 8;
constexpr size_t COPY_CHUNK = 8 * 1024;

WebServer server(80);
DNSServer dns;
bool g_active = false;
uint32_t g_lastRequest = 0;
void (*g_busyHook)() = nullptr;
char g_ssid[32];

// Clients that have loaded the portal. Their OS connectivity checks then get
// a "you are online" answer, which closes the captive sheet with "Done" and
// keeps the phone on this network.
uint32_t g_seen[MAX_CLIENTS];
size_t g_seenCount = 0;

bool seen(uint32_t ip) {
  for (size_t i = 0; i < g_seenCount; i++)
    if (g_seen[i] == ip) return true;
  return false;
}

void markSeen(uint32_t ip) {
  if (seen(ip)) return;
  if (g_seenCount < MAX_CLIENTS) {
    g_seen[g_seenCount++] = ip;
  } else {
    memmove(g_seen, g_seen + 1, (MAX_CLIENTS - 1) * sizeof g_seen[0]);
    g_seen[MAX_CLIENTS - 1] = ip;
  }
}

uint32_t clientIp() { return uint32_t(server.client().remoteIP()); }

void touch() {
  g_lastRequest = millis();
  if (g_busyHook) g_busyHook();
}

bool isOurHost() {
  String h = server.hostHeader();
  return h.isEmpty() || h == AP_IP.toString() || h.equalsIgnoreCase(MDNS_HOSTNAME ".local");
}

void redirectToPortal() {
  server.sendHeader("Location", "http://" + AP_IP.toString() + "/", true);
  server.sendHeader("Cache-Control", "no-store");
  server.send(302, "text/plain", "");
}

// ---------------------------------------------------------------- JSON

void appendJsonString(String& out, const char* s) {
  out += '"';
  for (; *s; s++) {
    if (*s == '"' || *s == '\\') out += '\\';
    out += *s;
  }
  out += '"';
}

void handleInfo() {
  touch();
  String j = "{\"ssid\":";
  appendJsonString(j, g_ssid);
  j += ",\"webapp\":";
  appendJsonString(j, WEBAPP_URL);
  j += ",\"total\":" + String(storage::totalBytes());
  j += ",\"used\":" + String(storage::usedBytes());
  j += ",\"sampleRate\":" + String(SAMPLE_RATE_HZ) + "}";
  server.sendHeader("Cache-Control", "no-store");
  server.send(200, "application/json", j);
}

void handleList() {
  touch();
  String j = "[";
  bool first = true;
  for (const auto& e : storage::listRecordings()) {
    if (!first) j += ',';
    first = false;
    j += "{\"name\":";
    appendJsonString(j, e.name);
    j += ",\"size\":" + String(e.size) + "}";
  }
  j += ']';
  server.sendHeader("Cache-Control", "no-store");
  server.send(200, "application/json", j);
}

// Selected names from ?f=REC0001.WAV,REC0002.WAV, or every recording.
std::vector<storage::Entry> selection() {
  auto all = storage::listRecordings();
  if (!server.hasArg("f")) return all;
  String f = "," + server.arg("f") + ",";
  std::vector<storage::Entry> out;
  for (const auto& e : all)
    if (f.indexOf("," + String(e.name) + ",") >= 0) out.push_back(e);
  return out;
}

// ---------------------------------------------------------------- downloads

void handleFile(const String& name) {
  File f = storage::openRecording(name.c_str());
  if (!f) {
    server.send(404, "text/plain", "not found");
    return;
  }
  server.sendHeader("Content-Disposition", "attachment; filename=\"" + name + "\"");
  server.sendHeader("Cache-Control", "no-store");
  server.setContentLength(f.size());
  server.send(200, "audio/wav", "");
  static uint8_t buf[COPY_CHUNK];
  size_t n;
  while ((n = f.read(buf, sizeof buf)) > 0) {
    server.sendContent(reinterpret_cast<const char*>(buf), n);
    touch();
    if (!server.client().connected()) break;
  }
}

// Standard CRC-32 (zlib/ZIP), chainable: crc = crc32Update(crc, ...) from 0.
uint32_t crc32Update(uint32_t crc, const uint8_t* p, size_t n) {
  static uint32_t table[256];
  if (!table[1]) {
    for (uint32_t i = 0; i < 256; i++) {
      uint32_t c = i;
      for (int k = 0; k < 8; k++) c = (c & 1) ? 0xEDB88320u ^ (c >> 1) : c >> 1;
      table[i] = c;
    }
  }
  crc = ~crc;
  while (n--) crc = table[(crc ^ *p++) & 0xFF] ^ (crc >> 8);
  return ~crc;
}

void putLe16(uint8_t* p, uint16_t v) {
  p[0] = v;
  p[1] = v >> 8;
}
void putLe32(uint8_t* p, uint32_t v) {
  for (int i = 0; i < 4; i++) p[i] = v >> (8 * i);
}

// Streams an uncompressed ZIP. Sizes are known up front, so Content-Length is
// exact and the phone shows real progress; CRCs are computed while streaming
// and written in data descriptors (flag bit 3) and the central directory.
void handleZip() {
  touch();
  auto files = selection();
  if (files.empty()) {
    server.send(404, "text/plain", "no recordings");
    return;
  }

  constexpr uint16_t FLAGS = 0x0008, DOS_DATE = (0 << 9) | (1 << 5) | 1;  // 1980-01-01
  uint64_t total = 22;
  for (const auto& e : files) {
    size_t nl = strlen(e.name);
    total += 30 + nl + e.size + 16 + 46 + nl;
  }
  if (total >= 0xFFFFFFFFull) {
    server.send(413, "text/plain", "selection too large for one ZIP, pick fewer files");
    return;
  }

  char disp[96];
  snprintf(disp, sizeof disp, "attachment; filename=\"pocketrec-%u-files.zip\"", (unsigned)files.size());
  server.sendHeader("Content-Disposition", disp);
  server.sendHeader("Cache-Control", "no-store");
  server.setContentLength(total);
  server.send(200, "application/zip", "");

  static uint8_t buf[COPY_CHUNK];
  std::vector<uint32_t> crcs, offsets;
  uint32_t offset = 0;
  bool ok = true;

  for (const auto& e : files) {
    size_t nl = strlen(e.name);
    uint8_t h[30];
    putLe32(h, 0x04034b50);
    putLe16(h + 4, 20);
    putLe16(h + 6, FLAGS);
    putLe16(h + 8, 0);  // stored
    putLe16(h + 10, 0);
    putLe16(h + 12, DOS_DATE);
    putLe32(h + 14, 0);  // CRC follows in the data descriptor
    putLe32(h + 18, e.size);
    putLe32(h + 22, e.size);
    putLe16(h + 26, nl);
    putLe16(h + 28, 0);
    server.sendContent(reinterpret_cast<const char*>(h), sizeof h);
    server.sendContent(e.name, nl);
    offsets.push_back(offset);

    // Always send exactly e.size bytes so the ZIP layout matches Content-Length.
    File f = storage::openRecording(e.name);
    uint32_t crc = 0, left = e.size;
    while (left && ok) {
      size_t want = left < sizeof buf ? left : sizeof buf;
      size_t n = f ? f.read(buf, want) : 0;
      if (n < want) {
        memset(buf + n, 0, want - n);  // card error mid-file: pad, keep the archive valid
        n = want;
      }
      crc = crc32Update(crc, buf, n);
      server.sendContent(reinterpret_cast<const char*>(buf), n);
      left -= n;
      touch();
      ok = server.client().connected();
    }
    if (!ok) return;
    crcs.push_back(crc);

    uint8_t d[16];
    putLe32(d, 0x08074b50);
    putLe32(d + 4, crc);
    putLe32(d + 8, e.size);
    putLe32(d + 12, e.size);
    server.sendContent(reinterpret_cast<const char*>(d), sizeof d);
    offset += 30 + nl + e.size + 16;
  }

  uint32_t cdStart = offset, cdSize = 0;
  for (size_t i = 0; i < files.size(); i++) {
    const auto& e = files[i];
    size_t nl = strlen(e.name);
    uint8_t c[46];
    putLe32(c, 0x02014b50);
    putLe16(c + 4, 20);
    putLe16(c + 6, 20);
    putLe16(c + 8, FLAGS);
    putLe16(c + 10, 0);
    putLe16(c + 12, 0);
    putLe16(c + 14, DOS_DATE);
    putLe32(c + 16, crcs[i]);
    putLe32(c + 20, e.size);
    putLe32(c + 24, e.size);
    putLe16(c + 28, nl);
    putLe16(c + 30, 0);
    putLe16(c + 32, 0);
    putLe16(c + 34, 0);
    putLe16(c + 36, 0);
    putLe32(c + 38, 0);
    putLe32(c + 42, offsets[i]);
    server.sendContent(reinterpret_cast<const char*>(c), sizeof c);
    server.sendContent(e.name, nl);
    cdSize += 46 + nl;
  }

  uint8_t end[22];
  putLe32(end, 0x06054b50);
  putLe16(end + 4, 0);
  putLe16(end + 6, 0);
  putLe16(end + 8, files.size());
  putLe16(end + 10, files.size());
  putLe32(end + 12, cdSize);
  putLe32(end + 16, cdStart);
  putLe16(end + 20, 0);
  server.sendContent(reinterpret_cast<const char*>(end), sizeof end);
  Serial.printf("[wifi] sent ZIP of %u files\n", (unsigned)files.size());
}

void handleDelete() {
  touch();
  if (!server.hasArg("f")) {
    server.send(400, "text/plain", "missing f");
    return;
  }
  int removed = 0;
  for (const auto& e : selection())
    if (storage::removeRecording(e.name)) removed++;
  Serial.printf("[wifi] deleted %d files\n", removed);
  server.send(200, "application/json", "{\"deleted\":" + String(removed) + "}");
}

// ---------------------------------------------------------------- captive portal

void handleRoot() {
  touch();
  if (!isOurHost()) return redirectToPortal();
  markSeen(clientIp());
  server.sendHeader("Cache-Control", "no-store");
  server.send_P(200, "text/html", PORTAL_HTML);
}

// OS connectivity checks. Until the phone has loaded the portal they are
// redirected (which opens the captive sheet); afterwards they get the
// expected "online" answer.
bool handleConnectivityCheck(const String& uri) {
  bool ok = seen(clientIp());
  if (uri == "/hotspot-detect.html" || uri == "/library/test/success.html") {  // Apple
    if (!ok) return redirectToPortal(), true;
    server.send(200, "text/html", "<HTML><HEAD><TITLE>Success</TITLE></HEAD><BODY>Success</BODY></HTML>");
    return true;
  }
  if (uri == "/generate_204" || uri == "/gen_204") {  // Android
    if (!ok) return redirectToPortal(), true;
    server.send(204, "text/plain", "");
    return true;
  }
  if (uri == "/connecttest.txt" || uri == "/ncsi.txt") {  // Windows
    if (!ok) return redirectToPortal(), true;
    server.send(200, "text/plain", uri == "/ncsi.txt" ? "Microsoft NCSI" : "Microsoft Connect Test");
    return true;
  }
  return false;
}

void handleNotFound() {
  touch();
  String uri = server.uri();
  if (handleConnectivityCheck(uri)) return;
  if (isOurHost() && uri.startsWith("/rec/")) return handleFile(uri.substring(5));
  redirectToPortal();
}

}  // namespace

bool start() {
  if (g_active || !storage::mounted()) return false;

  uint8_t mac[6];
  WiFi.macAddress(mac);
  snprintf(g_ssid, sizeof g_ssid, "%s%02X%02X", WIFI_SSID_PREFIX, mac[4], mac[5]);

  WiFi.mode(WIFI_AP);
  WiFi.softAPConfig(AP_IP, AP_IP, IPAddress(255, 255, 255, 0));
  if (!WiFi.softAP(g_ssid, settings::get().wifiPassword, WIFI_CHANNEL, 0, 4)) {
    Serial.println("[wifi] softAP failed");
    WiFi.mode(WIFI_OFF);
    return false;
  }
  // Lower than the default to soften current spikes on the small LiPo; the
  // phone is within arm's reach.
  WiFi.setTxPower(WIFI_TX_POWER);

  dns.setErrorReplyCode(DNSReplyCode::NoError);
  dns.start(53, "*", AP_IP);
  MDNS.begin(MDNS_HOSTNAME);
  MDNS.addService("http", "tcp", 80);

  g_seenCount = 0;
  server.on("/", handleRoot);
  server.on("/api/info", handleInfo);
  server.on("/api/list", handleList);
  server.on("/api/zip", handleZip);
  server.on("/api/delete", HTTP_POST, handleDelete);
  server.onNotFound(handleNotFound);
  server.begin();

  g_active = true;
  g_lastRequest = millis();
  Serial.printf("[wifi] access point %s up at http://%s\n", g_ssid, AP_IP.toString().c_str());
  return true;
}

void stop() {
  if (!g_active) return;
  server.stop();
  dns.stop();
  MDNS.end();
  WiFi.softAPdisconnect(true);
  WiFi.mode(WIFI_OFF);
  g_active = false;
  Serial.println("[wifi] off");
}

bool active() { return g_active; }

void loop() {
  if (!g_active) return;
  dns.processNextRequest();
  server.handleClient();
}

uint32_t lastRequestMs() { return g_lastRequest; }

void setBusyHook(void (*hook)()) { g_busyHook = hook; }

}  // namespace wifisync
