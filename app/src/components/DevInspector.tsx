import { useEffect, useState } from "react";

// Dev-only "point at it" tool. Hold Alt and hover: the element under the
// cursor is outlined with its source location. Alt+click copies a reference
// like `app/src/components/CompileBar.tsx:212 (CompileBar) <button> "Fix for new patch"`
// to paste into a chat. The data-eim-src tags come from app/dev/sourceTagPlugin.ts,
// which only runs under the Vite dev server, so this renders nothing in builds.

type Hit = { el: HTMLElement; src: string; rect: DOMRect };

const ATTR = "data-eim-src";

function findTagged(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? (target.closest(`[${ATTR}]`) as HTMLElement | null) : null;
}

function snippet(el: HTMLElement): string {
  const label =
    el.getAttribute("aria-label") ||
    el.getAttribute("title") ||
    (el as HTMLInputElement).placeholder ||
    el.innerText ||
    "";
  const flat = label.replace(/\s+/g, " ").trim();
  return flat.length > 48 ? flat.slice(0, 47) + "..." : flat;
}

function describe(el: HTMLElement): string {
  const [loc, comp] = splitSrc(el.getAttribute(ATTR) ?? "");
  const text = snippet(el);
  let out = `${loc}${comp ? ` (${comp})` : ""} <${el.tagName.toLowerCase()}>${text ? ` "${text}"` : ""}`;
  // One step of context: the nearest ancestor from a different component.
  let up = el.parentElement ? findTagged(el.parentElement) : null;
  while (up && splitSrc(up.getAttribute(ATTR) ?? "")[1] === comp) {
    up = up.parentElement ? findTagged(up.parentElement) : null;
  }
  if (up) {
    const [uLoc, uComp] = splitSrc(up.getAttribute(ATTR) ?? "");
    out += `, inside ${uComp ?? "?"} (${uLoc})`;
  }
  return out;
}

function splitSrc(src: string): [string, string | undefined] {
  const i = src.indexOf(" ");
  return i < 0 ? [src, undefined] : [src.slice(0, i), src.slice(i + 1)];
}

export function DevInspector() {
  const [hit, setHit] = useState<Hit | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    const pick = (e: MouseEvent) => {
      if (!e.altKey) {
        setHit(null);
        return;
      }
      const el = findTagged(e.target);
      setHit(el ? { el, src: el.getAttribute(ATTR) ?? "", rect: el.getBoundingClientRect() } : null);
    };
    const swallow = (e: MouseEvent) => {
      if (!e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
    };
    const click = (e: MouseEvent) => {
      if (!e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      const el = findTagged(e.target);
      if (!el) return;
      void navigator.clipboard.writeText(describe(el)).then(() => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1200);
      });
    };
    const keyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt") setHit(null);
    };
    // Plain Alt would otherwise move focus to nothing useful in some webviews.
    const keyDown = (e: KeyboardEvent) => {
      if (e.key === "Alt") e.preventDefault();
    };
    const clear = () => setHit(null);
    window.addEventListener("mousemove", pick, true);
    window.addEventListener("mousedown", swallow, true);
    window.addEventListener("mouseup", swallow, true);
    window.addEventListener("click", click, true);
    window.addEventListener("keyup", keyUp, true);
    window.addEventListener("keydown", keyDown, true);
    window.addEventListener("blur", clear);
    window.addEventListener("scroll", clear, true);
    return () => {
      window.removeEventListener("mousemove", pick, true);
      window.removeEventListener("mousedown", swallow, true);
      window.removeEventListener("mouseup", swallow, true);
      window.removeEventListener("click", click, true);
      window.removeEventListener("keyup", keyUp, true);
      window.removeEventListener("keydown", keyDown, true);
      window.removeEventListener("blur", clear);
      window.removeEventListener("scroll", clear, true);
    };
  }, []);

  if (!hit) return null;
  const { rect, src } = hit;
  const [loc, comp] = splitSrc(src);
  const below = rect.top < 28;
  return (
    <div style={{ position: "fixed", inset: 0, pointerEvents: "none", zIndex: 2147483647 }}>
      <div
        style={{
          position: "fixed",
          left: rect.left,
          top: rect.top,
          width: rect.width,
          height: rect.height,
          outline: "2px solid #ff4fd8",
          background: "rgba(255, 79, 216, 0.08)",
          borderRadius: 2,
        }}
      />
      <div
        style={{
          position: "fixed",
          left: Math.max(4, Math.min(rect.left, window.innerWidth - 420)),
          top: below ? rect.bottom + 4 : rect.top - 24,
          maxWidth: 420,
          padding: "2px 8px",
          font: "11px/18px ui-monospace, Consolas, monospace",
          color: "#fff",
          background: copied ? "#1f9d55" : "#2a0d26",
          border: "1px solid #ff4fd8",
          borderRadius: 4,
          whiteSpace: "nowrap",
          overflow: "hidden",
          textOverflow: "ellipsis",
        }}
      >
        {copied ? "Copied - paste it into the chat" : `${comp ? comp + "  " : ""}${loc.replace(/^app\/src\//, "")}  <${hit.el.tagName.toLowerCase()}>`}
      </div>
    </div>
  );
}
