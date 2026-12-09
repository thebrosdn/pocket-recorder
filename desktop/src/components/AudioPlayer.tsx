import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { Pause, Play, RotateCcw, RotateCw } from "lucide-react";
import { clock } from "../format";

export interface PlayerHandle {
  seek: (ms: number, play?: boolean) => void;
}

const RATES = [1, 1.25, 1.5, 2];

const AudioPlayer = forwardRef<PlayerHandle, { path: string; onTime?: (ms: number) => void }>(function AudioPlayer(
  { path, onTime },
  ref,
) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [length, setLength] = useState(0);
  const [rate, setRate] = useState(1);

  useImperativeHandle(ref, () => ({
    seek(ms, play = true) {
      const a = audio.current;
      if (!a) return;
      a.currentTime = ms / 1000;
      if (play) a.play().catch(() => {});
    },
  }));

  useEffect(() => {
    if (audio.current) audio.current.playbackRate = rate;
  }, [rate]);

  const toggle = () => {
    const a = audio.current;
    if (!a) return;
    if (a.paused) a.play().catch(() => {});
    else a.pause();
  };
  const skip = (s: number) => {
    if (audio.current) audio.current.currentTime = Math.max(0, audio.current.currentTime + s);
  };

  return (
    <div className="flex items-center gap-3 rounded-xl border border-stone-200 bg-stone-50 px-3 py-2">
      <audio
        ref={audio}
        src={convertFileSrc(path)}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onLoadedMetadata={(e) => setLength(e.currentTarget.duration * 1000)}
        onTimeUpdate={(e) => {
          const ms = e.currentTarget.currentTime * 1000;
          setTime(ms);
          onTime?.(ms);
        }}
      />
      <button onClick={() => skip(-10)} className="icon-btn" title="Back 10 s">
        <RotateCcw size={16} />
      </button>
      <button onClick={toggle} className="flex h-9 w-9 items-center justify-center rounded-full bg-stone-900 text-white">
        {playing ? <Pause size={16} /> : <Play size={16} className="ml-0.5" />}
      </button>
      <button onClick={() => skip(10)} className="icon-btn" title="Forward 10 s">
        <RotateCw size={16} />
      </button>
      <span className="w-24 text-xs tabular-nums text-stone-500">
        {clock(time)} / {clock(length || 0)}
      </span>
      <input
        type="range"
        min={0}
        max={length || 1}
        value={time}
        onChange={(e) => {
          if (audio.current) audio.current.currentTime = Number(e.target.value) / 1000;
        }}
        className="flex-1 accent-stone-800"
      />
      <button
        onClick={() => setRate(RATES[(RATES.indexOf(rate) + 1) % RATES.length])}
        className="w-12 rounded-md px-1.5 py-0.5 text-xs font-medium text-stone-600 hover:bg-stone-200"
        title="Playback speed"
      >
        {rate}x
      </button>
    </div>
  );
});

export default AudioPlayer;
