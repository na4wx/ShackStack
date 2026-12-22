import { MAX_VOLUME, setVolume, useVolume } from "./prefs";

/** The listening volume, the same wherever it is shown. */
export default function Volume({ onChange }: { onChange: (percent: number) => void }) {
  const volume = useVolume();
  return (
    <label className="volume">
      Volume
      <input type="range" aria-label="Headset volume" min={0} max={MAX_VOLUME} step={5} value={volume}
        onChange={(e) => {
          setVolume(+e.target.value);
          onChange(+e.target.value);
        }} />
      <span>{volume}%</span>
    </label>
  );
}
