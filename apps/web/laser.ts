/* Overlay laser layar penuh: titik mengikuti kursor OS (di-set Tauri via eval). */

const dot = document.getElementById("dot")!;
const halo = document.getElementById("halo")!;

interface LaserWindow extends Window {
  __laser?: (x: number, y: number) => void;
}
const laserWindow = window as LaserWindow;

laserWindow.__laser = (x: number, y: number): void => {
  const t = `translate3d(${x}px, ${y}px, 0)`;
  dot.style.transform = t;
  halo.style.transform = t;
};

document.addEventListener("mousemove", (e: MouseEvent) => {
  laserWindow.__laser?.(e.clientX, e.clientY);
});
