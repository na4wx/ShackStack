/** The standard messages of an FT8-style contact, to send by hand (WSJT-X's Tx1 to Tx6). */
export default function StandardMessages({ mine, grid, theirs, setTheirs, snr, fill }: {
  mine: string;
  grid: string;
  theirs: string;
  setTheirs: (call: string) => void;
  /** Their latest estimated SNR; without one there is no honest report to send. */
  snr: number | null;
  fill: (message: string) => void;
}) {
  const square = grid.slice(0, 4).toUpperCase();
  const report = snr === null ? null : `${snr < 0 ? "-" : "+"}${String(Math.abs(Math.round(snr))).padStart(2, "0")}`;
  const to = theirs && mine ? `${theirs} ${mine}` : null;
  const messages: [string, string | null][] = [
    ["Grid", to && `${to} ${square}`.trim()],
    ["Report", to && report && `${to} ${report}`],
    ["R report", to && report && `${to} R${report}`],
    ["RR73", to && `${to} RR73`],
    ["73", to && `${to} 73`],
    ["CQ", mine ? `CQ ${mine} ${square}`.trim() : null],
  ];
  return (
    <div className="row macros" role="group" aria-label="Standard messages">
      <input aria-label="Their callsign" placeholder="Their call" size={10} value={theirs}
        onChange={(e) => setTheirs(e.target.value.toUpperCase())} />
      {messages.map(([label, text]) => (
        <button key={label} type="button" disabled={!text} title={text ?? "Needs their call, and for reports a decode from them"}
          onClick={() => text && fill(text)}>{label}</button>
      ))}
    </div>
  );
}
