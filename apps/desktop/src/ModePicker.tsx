import { useEffect, useRef, useState } from "react";
import type { ModuleStatus } from "../../../packages/contracts/generated/ModuleStatus";
import { PREF, pref, setPref } from "./prefs";

const list = (key: string): string[] => {
  try {
    return JSON.parse(pref(key, "[]"));
  } catch {
    return [];
  }
};

/** Why a mode cannot do something, in a few words. */
const abilities = (m: ModuleStatus) =>
  m.fault ? "stopped" : !m.enabled ? "turned off" : m.manifest.capabilities.includes("transmit")
    || m.manifest.capabilities.includes("digital_voice") || m.manifest.capabilities.includes("image_send")
    ? "receive and send" : "receive only";

/** The searchable list of operating modes, with favorites and recent ones first. */
export default function ModePicker({ modules, active, disabled, onChoose }: {
  modules: ModuleStatus[];
  active: string | null;
  disabled: boolean;
  onChoose: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [favorites, setFavorites] = useState(() => list(PREF.favorites));
  const box = useRef<HTMLDivElement>(null);
  const current = modules.find((m) => m.manifest.id === active)?.manifest;

  useEffect(() => {
    if (!active) return;
    setPref(PREF.recent, JSON.stringify([active, ...list(PREF.recent).filter((id) => id !== active)].slice(0, 8)));
  }, [active]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", away);
    return () => window.removeEventListener("pointerdown", away);
  }, [open]);

  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = modules.filter((m) => {
    const text = `${m.manifest.name} ${m.manifest.family} ${m.manifest.description}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  const pick = (ids: string[]) => ids.flatMap((id) => found.filter((m) => m.manifest.id === id));
  const families = [...new Set(found.map((m) => m.manifest.family))];
  const groups: [string, ModuleStatus[]][] = [
    ...(words.length ? [] : [["Favorites", pick(favorites)], ["Recent", pick(list(PREF.recent))]] as [string, ModuleStatus[]][]),
    ...families.map((f): [string, ModuleStatus[]] => [f, found.filter((m) => m.manifest.family === f)]),
  ];
  const choose = (id: string) => {
    onChoose(id);
    setOpen(false);
    setQuery("");
  };
  const star = (id: string) => {
    const next = favorites.includes(id) ? favorites.filter((f) => f !== id) : [...favorites, id];
    setFavorites(next);
    setPref(PREF.favorites, JSON.stringify(next));
  };

  return (
    <div className="modepicker" ref={box} onKeyDown={(e) => e.key === "Escape" && setOpen(false)}>
      <button type="button" className="mode" aria-label="Operating mode" aria-haspopup="dialog" aria-expanded={open}
        disabled={disabled} onClick={() => setOpen(!open)}>
        {current?.name ?? "Choose…"}
      </button>
      {open && (
        <div className="modelist" role="dialog" aria-label="Choose an operating mode">
          <input autoFocus aria-label="Search modes" placeholder="Search modes" value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              const first = found.find((m) => m.enabled);
              if (e.key === "Enter" && first) choose(first.manifest.id);
            }} />
          <div className="groups">
            {groups.filter(([, items]) => items.length).map(([name, items]) => (
              <section key={name}>
                <h3>{name}</h3>
                {items.map((m) => (
                  <div className="row" key={m.manifest.id}>
                    <button type="button" className="choice" disabled={!m.enabled}
                      aria-current={m.manifest.id === active ? "true" : undefined}
                      title={m.fault ?? m.manifest.description} onClick={() => choose(m.manifest.id)}>
                      <span>{m.manifest.name}</span>
                      <span className="muted">{abilities(m)}</span>
                    </button>
                    <button type="button" className="star" aria-pressed={favorites.includes(m.manifest.id)}
                      aria-label={`Favorite ${m.manifest.name}`} onClick={() => star(m.manifest.id)}>
                      {favorites.includes(m.manifest.id) ? "★" : "☆"}
                    </button>
                  </div>
                ))}
              </section>
            ))}
            {found.length === 0 && <p className="muted">No mode matches.</p>}
          </div>
        </div>
      )}
    </div>
  );
}
