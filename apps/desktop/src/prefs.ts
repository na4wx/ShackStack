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
  /** Desktop app: "" runs this computer's station; "remote" and "ask" show the station choice at start. */
  station: "station",
  remoteUrl: "remoteStationUrl",
} as const;

export const pref = (key: string, fallback = "") => localStorage.getItem(key) ?? fallback;
export const setPref = (key: string, value: string) => localStorage.setItem(key, value);

// Stars saved under the earlier spelling of the key.
const earlier = localStorage.getItem("favouriteModes");
if (earlier !== null) {
  if (localStorage.getItem(PREF.favorites) === null) localStorage.setItem(PREF.favorites, earlier);
  localStorage.removeItem("favouriteModes");
}
