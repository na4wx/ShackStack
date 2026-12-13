import { availableMonitors, getCurrentWindow, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/window";

const KEY = "windowGeometry";

/** Puts the window back where it was, if a display still covers that spot, then keeps track. */
export async function rememberWindow() {
  const window_ = getCurrentWindow();
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (saved) {
      const visible = (await availableMonitors()).some((m) =>
        saved.x + 80 > m.position.x && saved.x < m.position.x + m.size.width - 80 &&
        saved.y >= m.position.y && saved.y < m.position.y + m.size.height - 80);
      await window_.setSize(new PhysicalSize(saved.width, saved.height));
      if (visible) await window_.setPosition(new PhysicalPosition(saved.x, saved.y));
    }
  } catch {
    localStorage.removeItem(KEY);
  }
  const save = async () => {
    if ((await window_.isFullscreen()) || (await window_.isMinimized())) return;
    const [{ width, height }, { x, y }] = [await window_.innerSize(), await window_.outerPosition()];
    localStorage.setItem(KEY, JSON.stringify({ width, height, x, y }));
  };
  await window_.onResized(() => void save());
  await window_.onMoved(() => void save());
}
