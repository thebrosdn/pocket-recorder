import { useEffect, useState } from "react";
import { BatteryCharging } from "lucide-react";
import type { CardInfo } from "../api";

// Must match the firmware's estimate (firmware/include/config.h).
const CHARGE_MA = 90;
const RECORD_MA = 75;

// When each status file was first seen, so the charge since plug-in can be
// added (the recorder can't update the file while the computer has the card).
const firstSeen = new Map<string, number>();

function hoursMinutes(min: number): string {
  const h = Math.floor(min / 60);
  const m = Math.round(min % 60);
  return h ? `${h} h ${m} min` : `${m} min`;
}

export default function RecorderBattery({ card }: { card: CardInfo }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(t);
  }, []);

  const s = card.status;
  if (!s || !s.batteryMah) return null;
  const key = `${card.root}|${s.boot}|${s.batteryMahLeft}`;
  if (!firstSeen.has(key)) firstSeen.set(key, now);
  const hours = (now - firstSeen.get(key)!) / 3_600_000;
  const mah = Math.min(s.batteryMah, s.batteryMahLeft + CHARGE_MA * hours);
  const pct = Math.round((mah * 100) / s.batteryMah);
  const minutes = (mah / RECORD_MA) * 60;
  const full = mah >= s.batteryMah;

  return (
    <div className="mb-4 flex items-center justify-between rounded-xl border border-stone-200 bg-stone-50 px-4 py-3">
      <div className="flex items-center gap-3 text-stone-800">
        <BatteryCharging size={20} className={pct < 20 ? "text-red-600" : "text-emerald-600"} />
        <div>
          <div>
            Recorder battery <b>about {pct}%</b> · roughly <b>{hoursMinutes(minutes)}</b> of recording left
          </div>
          <div className="text-sm text-stone-500">
            {full ? "Fully charged" : "Charging"} · estimate, the recorder can't measure its battery ({s.batteryMah} mAh)
          </div>
        </div>
      </div>
      <div className="h-2 w-24 overflow-hidden rounded-full bg-stone-200">
        <div className={`h-full ${pct < 20 ? "bg-red-500" : "bg-emerald-500"}`} style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}
