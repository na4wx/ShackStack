import { useEffect, useRef, useState } from "react";
import type { MapData } from "../../../packages/contracts/generated/MapData";
import type { MapPoint } from "../../../packages/contracts/generated/MapPoint";
import type { Satellite } from "../../../packages/contracts/generated/Satellite";
import { message, send } from "./api";

import coastline from "./coastline.json";

const rad = Math.PI / 180;

function draw(canvas: HTMLCanvasElement, data: MapData, selected: MapPoint | null) {
  const width = Math.round(canvas.clientWidth * devicePixelRatio);
  const height = Math.round(width / 2);
  Object.assign(canvas, { width, height });
  const g = canvas.getContext("2d")!;
  const css = getComputedStyle(document.documentElement);
  const colour = (n: string) => css.getPropertyValue(n);
  const x = (lon: number) => ((lon + 180) / 360) * width;
  const y = (lat: number) => ((90 - lat) / 180) * height;
  g.fillStyle = colour("--panel");
  g.fillRect(0, 0, width, height);

  // Night side: beyond the terminator from the sun.
  const [sunLat, sunLon] = data.subsolar;
  g.fillStyle = "#0006";
  for (let px = 0; px < width; px += 3) {
    const lon = (px / width) * 360 - 180;
    const limit = Math.atan(-Math.cos((lon - sunLon) * rad) / Math.tan((sunLat || 0.001) * rad)) / rad;
    if (sunLat >= 0) g.fillRect(px, y(limit), 3, height - y(limit));
    else g.fillRect(px, 0, 3, y(limit));
  }

  // Natural Earth coastlines, each a flat list of longitude and latitude.
  g.strokeStyle = colour("--muted");
  g.lineWidth = devicePixelRatio;
  g.beginPath();
  for (const line of coastline as number[][]) {
    g.moveTo(x(line[0]), y(line[1]));
    for (let i = 2; i < line.length; i += 2) g.lineTo(x(line[i]), y(line[i + 1]));
  }
  g.stroke();

  g.strokeStyle = colour("--line");
  g.fillStyle = colour("--muted");
  g.font = `${10 * devicePixelRatio}px ui-monospace, monospace`;
  g.lineWidth = 1;
  // Maidenhead fields: 20 by 10 degrees.
  for (let i = 0; i <= 18; i++) g.strokeRect(x(-180 + i * 20), 0, 0, height);
  for (let j = 0; j <= 18; j++) g.strokeRect(0, y(-90 + j * 10), width, 0);
  if (width > 700) {
    for (let i = 0; i < 18; i++)
      for (let j = 0; j < 18; j++)
        g.fillText(String.fromCharCode(65 + i) + String.fromCharCode(65 + j), x(-180 + i * 20) + 3, y(-90 + j * 10) - 3);
  }

  const dot = (lat: number, lon: number, r: number, fill: string) => {
    g.fillStyle = fill;
    g.beginPath();
    g.arc(x(lon), y(lat), r * devicePixelRatio, 0, 7);
    g.fill();
  };
  if (selected) {
    g.strokeStyle = colour("--accent");
    g.lineWidth = 2 * devicePixelRatio;
    g.beginPath();
    let last: number | null = null;
    for (const [lat, lon] of selected.path) {
      // Break the line where the path crosses the antimeridian.
      if (last === null || Math.abs(lon - last) > 180) g.moveTo(x(lon), y(lat));
      else g.lineTo(x(lon), y(lat));
      last = lon;
    }
    g.stroke();
  }
  data.points.forEach((p) => dot(p.lat, p.lon, p === selected ? 6 : 3.5, colour("--accent")));
  data.heard.forEach((h) => dot(h.lat, h.lon, 3, colour("--hot-raw")));
  if (data.home) dot(data.home[0], data.home[1], 5, colour("--warn"));
  dot(sunLat, sunLon, 6, "#ffd54a");
}

const clock = (s: number) => new Date(s * 1000).toISOString().slice(5, 16).replace("T", " ");

function Satellites() {
  const [elements, setElements] = useState("");
  const [satellites, setSatellites] = useState<Satellite[]>([]);
  const [status, setStatus] = useState("");
  const load = () =>
    send({ type: "satellites", hours: 24 })
      .then((r) => {
        if (r.type === "satellites") setSatellites(r.data);
        setStatus("");
      })
      .catch((e) => setStatus(message(e)));
  return (
    <details>
      <summary>Satellite passes</summary>
      <p className="muted">Paste two-line elements you obtained yourself. Passes are computed on this computer.</p>
      <textarea aria-label="Two-line elements" rows={4} value={elements} onChange={(e) => setElements(e.target.value)} />
      <div className="row">
        <button disabled={!elements.trim()} onClick={() => void send({ type: "set_elements", text: elements })
          .then(load)
          .catch((e) => setStatus(message(e)))}>Save elements</button>
        <button onClick={() => void load()}>Next 24 h</button>
      </div>
      <p role="status" className="warn">{status}</p>
      {satellites.map((s) => (
        <div key={s.name}>
          <h3>{s.name}</h3>
          <p className={s.stale ? "warn" : "muted"}>
            Elements {s.element_age_days.toFixed(1)} days old{s.stale && " — too old to rely on"}.
            {s.elevation_deg !== null && ` Now az ${s.azimuth_deg!.toFixed(0)}°, el ${s.elevation_deg.toFixed(0)}°.`}
          </p>
          <table>
            <thead><tr><th>AOS (UTC)</th><th>LOS</th><th>Max el</th><th>Az rise / peak / set</th></tr></thead>
            <tbody>
              {s.passes.map((p) => (
                <tr key={p.aos_unix_s}>
                  <td>{clock(p.aos_unix_s)}</td><td>{clock(p.los_unix_s)}</td><td>{p.max_elevation_deg.toFixed(0)}°</td>
                  <td>{[p.aos_azimuth_deg, p.max_azimuth_deg, p.los_azimuth_deg].map((a) => `${a.toFixed(0)}°`).join(" / ")}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ))}
    </details>
  );
}

export default function MapView({ startPractice, theme }: { startPractice: boolean; theme: string }) {
  const [practice, setPractice] = useState(startPractice);
  const [data, setData] = useState<MapData | null>(null);
  const [selected, setSelected] = useState<MapPoint | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const load = () => void send({ type: "map", practice }).then((r) => r.type === "map" && setData(r.data));
    load();
    const id = setInterval(load, 60_000);
    setSelected(null);
    return () => clearInterval(id);
  }, [practice]);
  useEffect(() => {
    const paint = () => canvas.current && data && draw(canvas.current, data, selected);
    paint();
    window.addEventListener("resize", paint);
    return () => window.removeEventListener("resize", paint);
  }, [data, selected, theme]);

  return (
    <section className="panel page map">
      <div className="row wrap">
        <h2>Map</h2>
        <label><input type="checkbox" checked={practice} onChange={(e) => setPractice(e.target.checked)} /> Practice log</label>
        <span className="muted">
          Natural Earth coastlines and Maidenhead fields. Night side shaded.
          {data && !data.home && " Set a profile grid for distances."}
          {!!data?.without_grid && ` ${data.without_grid} contacts have no grid.`}
        </span>
      </div>
      <canvas ref={canvas} role="img" aria-label="World map of logged contacts" />
      <div className="row wrap">
        {data?.points.slice(0, 200).map((p) => (
          <button key={p.call + p.grid} aria-pressed={p === selected} onClick={() => setSelected(p)}>{p.call}</button>
        ))}
        {data?.points.length === 0 && <span className="muted">No contacts with a grid yet.</span>}
      </div>
      {selected && (
        <p role="status">
          <strong>{selected.call}</strong> {selected.grid} (grid center, approximate).
          {selected.km !== null &&
            ` Short path ${selected.km.toFixed(0)} km at ${selected.bearing_deg!.toFixed(0)}°; long path ${selected.long_km!.toFixed(0)} km at ${selected.long_bearing_deg!.toFixed(0)}°.`}
        </p>
      )}
      <Satellites />
    </section>
  );
}
