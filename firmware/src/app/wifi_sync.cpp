#ifdef BOARD_V5
#include "wifi_sync.h"

#include <Arduino.h>
#include <ESPmDNS.h>
#include <SD.h>
#include <WebServer.h>
#include <WiFi.h>

#include "battery_est.h"
#include "config.h"
#include "event_log.h"
#include "settings.h"
#include "storage.h"
#include "ui_format.h"

namespace wifisync {
namespace {

constexpr size_t COPY_CHUNK = 8 * 1024;

WebServer server(80);
bool g_routesSet = false;
bool g_active = false, g_joined = false, g_sending = false;
uint32_t g_startedAt = 0, g_lastFetch = 0, g_windowMs = 0;
char g_detail[24] = "";
char g_address[24] = "";
bool (*g_hook)() = nullptr;

bool allowed() {
  if (server.authenticate(WIFI_USER, settings::get().syncKey)) return true;
  server.requestAuthentication(BASIC_AUTH, "PocketRecorder");
  return false;
}

void sendJson(const String& j) {
  server.sendHeader("Cache-Control", "no-store");
  server.send(200, "application/json", j);
}

void handleInfo() {
  if (!allowed()) return;
  sendJson("{\"name\":\"PocketRecorder\",\"battery\":" + String(battery_est::percent()) +
           ",\"sampleRate\":" + String(SAMPLE_RATE_HZ) + ",\"firmware\":\"" __DATE__ "\"}");
}

// Names come from storage::listRecordings(), so they are always REC####.WAV
// and need no escaping.
void handleList() {
  if (!allowed()) return;
  String j = "[";
  for (const auto& e : storage::listRecordings()) {
    if (j.length() > 1) j += ',';
    j += "{\"name\":\"" + String(e.name) + "\",\"size\":" + String(e.size) + "}";
  }
  sendJson(j + "]");
}

void handlePage() {
  if (!allowed()) return;
  String h = "<!doctype html><meta name=viewport content='width=device-width'><title>PocketRecorder</title>"
             "<style>body{font:18px system-ui;margin:2em auto;max-width:30em;padding:0 1em}li{margin:.6em 0}</style>"
             "<h1>PocketRecorder</h1><ul>";
  for (const auto& e : storage::listRecordings()) {
    char len[16];
    uint32_t pcm = e.size > storage::WAV_HEADER_BYTES ? e.size - storage::WAV_HEADER_BYTES : 0;
    ui::clock(len, sizeof len, pcm / 2 / SAMPLE_RATE_HZ);
    h += "<li><a download href='/rec/" + String(e.name) + "'>" + e.name + "</a> " + len;
  }
  server.sendHeader("Cache-Control", "no-store");
  server.send(200, "text/html", h + "</ul>");
}

void sendMarks(String wav) {
  char path[20], mrk[20];
  snprintf(path, sizeof path, "/%s", wav.c_str());
  storage::markPathFor(path, mrk, sizeof mrk);
  File f = SD.exists(mrk) ? SD.open(mrk, FILE_READ) : File();
  if (!f) return server.send(404, "text/plain", "no bookmarks");
  server.streamFile(f, "text/plain");
}

void sendWav(const String& name) {
  File f = storage::openRecording(name.c_str());
  if (!f) return server.send(404, "text/plain", "not found");

  const uint32_t size = f.size();
  uint32_t from = 0;
  bool partial = ui::rangeStart(server.header("Range").c_str(), size, from) && f.seek(from);
  if (!partial) {
    from = 0;
    f.seek(0);
  } else {
    char r[48];
    snprintf(r, sizeof r, "bytes %lu-%lu/%lu", (unsigned long)from, (unsigned long)(size - 1),
             (unsigned long)size);
    server.sendHeader("Content-Range", r);
  }
  server.sendHeader("Accept-Ranges", "bytes");
  server.setContentLength(size - from);
  server.send(partial ? 206 : 200, "audio/wav", "");

  strlcpy(g_detail, name.c_str(), sizeof g_detail);
  g_sending = true;
  static uint8_t buf[COPY_CHUNK];
  uint32_t left = size - from;
  bool cut = false;
  while (left && !cut) {
    size_t n = f.read(buf, left < sizeof buf ? left : sizeof buf);
    if (!n) break;  // card error: the short body tells the client
    server.sendContent(reinterpret_cast<const char*>(buf), n);
    left -= n;
    cut = !server.client().connected() || (g_hook && g_hook());
  }
  if (left) server.client().stop();
  g_sending = false;
  strlcpy(g_detail, g_address, sizeof g_detail);
  g_lastFetch = millis();
  evlog::log("wifi sent %s%s", name.c_str(), left ? " (cut short)" : "");
}

void handleOther() {
  if (!allowed()) return;
  String uri = server.uri();
  if (server.method() != HTTP_GET || !uri.startsWith("/rec/"))
    return server.send(404, "text/plain", "not found");
  String name = uri.substring(5);
  name.toUpperCase();
  bool marks = name.endsWith(".MRK");
  if (marks) name = name.substring(0, name.length() - 4) + ".WAV";
  if (!storage::isRecordingName(name.c_str())) return server.send(404, "text/plain", "not found");
  if (marks) sendMarks(name);
  else sendWav(name);
}

}  // namespace

bool configured() {
  const Settings& s = settings::get();
  return s.wifiName[0] && s.syncKey[0];
}

bool start(uint32_t windowMs) {
  if (g_active) {
    if (windowMs > g_windowMs) g_windowMs = windowMs;
    return true;
  }
  if (!configured()) return false;
  if (!g_routesSet) {
    g_routesSet = true;
    static const char* headers[] = {"Range"};
    server.collectHeaders(headers, 1);
    server.on("/", HTTP_GET, handlePage);
    server.on("/api/info", HTTP_GET, handleInfo);
    server.on("/api/list", HTTP_GET, handleList);
    server.onNotFound(handleOther);
  }
  const Settings& s = settings::get();
  WiFi.persistent(false);
  WiFi.setHostname(WIFI_HOSTNAME);
  WiFi.mode(WIFI_STA);
  WiFi.begin(s.wifiName, s.wifiPassword[0] ? s.wifiPassword : nullptr);
  g_active = true;
  g_joined = false;
  g_windowMs = windowMs;
  g_startedAt = millis();
  g_detail[0] = 0;
  return true;
}

void stop() {
  if (!g_active) return;
  if (g_joined) {
    server.stop();
    MDNS.end();
  }
  WiFi.disconnect(true);
  WiFi.mode(WIFI_OFF);
  g_active = g_joined = false;
}

bool loop() {
  if (!g_active) return false;
  bool up = WiFi.status() == WL_CONNECTED;
  if (!g_joined) {
    if (!up) {
      if (millis() - g_startedAt < WIFI_JOIN_MS) return true;
      evlog::log("wifi: home network not found");
      return false;
    }
    g_joined = true;
    g_lastFetch = millis();
    strlcpy(g_address, WiFi.localIP().toString().c_str(), sizeof g_address);
    strlcpy(g_detail, g_address, sizeof g_detail);
    if (MDNS.begin(WIFI_HOSTNAME)) MDNS.addService("pocketrec", "tcp", 80);
    server.begin();
    evlog::log("wifi joined, address %s", g_address);
    return true;
  }
  if (!up) {
    evlog::log("wifi: connection lost");
    return false;
  }
  server.handleClient();
  // Only fetching a recording keeps it up, so an app that polls can't drain the battery.
  return millis() - g_lastFetch < g_windowMs;
}

bool active() { return g_active; }
bool joined() { return g_joined; }
const char* detail() { return g_detail; }
bool sending() { return g_sending; }
void setBusyHook(bool (*hook)()) { g_hook = hook; }

}  // namespace wifisync
#endif  // BOARD_V5
