/** Choices made once in Settings and used on the operating screen. */
export const PREF = {
  input: "lastInput",
  mode: "lastMode",
  radioOutput: "radioOutput",
  radioLevel: "radioLevel",
  mic: "mic",
  headset: "headset",
  volume: "headsetVolume",
  favorites: "favoriteModes",
  recent: "recentModes",
  midi: "midi",
  step: "tuneStep",
  keyType: "handKeyType",
  lowPower: "lowPower",
} as const;

export const pref = (key: string, fallback = "") => localStorage.getItem(key) ?? fallback;
export const setPref = (key: string, value: string) => localStorage.setItem(key, value);

// Stars saved under the earlier spelling of the key.
const earlier = localStorage.getItem("favouriteModes");
if (earlier !== null) {
  if (localStorage.getItem(PREF.favorites) === null) localStorage.setItem(PREF.favorites, earlier);
  localStorage.removeItem("favouriteModes");
}
