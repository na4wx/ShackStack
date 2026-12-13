import { useEffect, useRef, useState } from "react";
import type { OutputEvent } from "../../../packages/contracts/generated/OutputEvent";
import Icon from "./icons";

interface Image {
  id: number;
  canvas: HTMLCanvasElement;
  lines: number;
  seq: number;
}

/** Pictures outlive the event buffer and a change of workspace. */
const kept: { session: number; images: Image[]; seq: number } = { session: -1, images: [], seq: 0 };
/** Older pictures are dropped; the operator saves the ones worth keeping. */
const KEEP = 8;

function draw(events: OutputEvent[]) {
  for (const { seq, output } of events) {
    if (seq <= kept.seq || output.kind !== "image_row") continue;
    let image = kept.images.find((i) => i.id === output.image);
    if (!image) {
      const canvas = document.createElement("canvas");
      canvas.width = output.width;
      canvas.height = output.height;
      image = { id: output.image, canvas, lines: 0, seq };
      kept.images = [image, ...kept.images].slice(0, KEEP);
    }
    const bytes = atob(output.rgb);
    const row = new ImageData(output.width, 1);
    for (let x = 0; x < output.width; x++) {
      for (let c = 0; c < 3; c++) row.data[x * 4 + c] = bytes.charCodeAt(x * 3 + c);
      row.data[x * 4 + 3] = 255;
    }
    image.canvas.getContext("2d")?.putImageData(row, 0, output.y);
    image.lines = Math.max(image.lines, output.y + 1);
    image.seq = seq;
  }
  kept.seq = Math.max(kept.seq, events.at(-1)?.seq ?? 0);
}

/** Received pictures, newest first, growing line by line. */
export default function Pictures({ events, session, empty }: { events: OutputEvent[]; session: number; empty: string }) {
  const [, redraw] = useState(0);
  const main = useRef<HTMLDivElement>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  useEffect(() => {
    if (kept.session !== session) Object.assign(kept, { session, images: [], seq: 0 });
    draw(events);
    redraw(kept.seq);
  }, [events, session]);
  const shown = kept.images.find((i) => i.id === chosen) ?? kept.images[0];
  useEffect(() => {
    if (!shown || !main.current) return;
    shown.canvas.setAttribute("aria-label", `Received picture ${shown.id}, ${shown.lines} lines`);
    main.current.replaceChildren(shown.canvas);
  });

  if (!shown) return <div className="pictures"><p className="muted">{empty}</p></div>;
  return (
    <div className="pictures">
      <div className="picture" ref={main} />
      <div className="row">
        <span className="muted mono">{shown.lines} of {shown.canvas.height} lines</span>
        {kept.images.length > 1 && (
          <select aria-label="Picture" value={shown.id} onChange={(e) => setChosen(+e.target.value)}>
            {kept.images.map((i) => <option key={i.id} value={i.id}>Picture {i.id}</option>)}
          </select>
        )}
        <button type="button" onClick={() => {
          const link = document.createElement("a");
          link.href = shown.canvas.toDataURL("image/png");
          link.download = `picture-${new Date().toISOString().slice(0, 19).replace(/:/g, "")}.png`;
          link.click();
        }}><Icon name="save" />Save PNG</button>
      </div>
    </div>
  );
}

/** Reads an image file into the RGB bytes the station sends. */
export async function readPicture(file: File): Promise<{ width: number; height: number; rgb: string; preview: string }> {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, 800 / bitmap.width, 616 / bitmap.height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(bitmap.width * scale));
  canvas.height = Math.max(1, Math.round(bitmap.height * scale));
  const context = canvas.getContext("2d")!;
  context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
  let binary = "";
  for (let i = 0; i < data.length; i += 4) binary += String.fromCharCode(data[i], data[i + 1], data[i + 2]);
  return { width: canvas.width, height: canvas.height, rgb: btoa(binary), preview: canvas.toDataURL("image/png") };
}
