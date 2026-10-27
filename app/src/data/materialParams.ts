/**
 * The handful of `pbr.vfx` material parameters the hero Material panel edits,
 * with the shader's own defaults and ranges (its feature block declares them;
 * a parameter missing from a material has the default, and it only acts while
 * its `F_*` switch is on). Colours are written the way an artist picks them
 * (gamma) - the shader linearises them before they multiply a texture.
 */
import type { HeroMaterialLook } from "../types";

export const MATERIAL_PARAMS = {
  /** `g_vColorTint1`: multiplied into the colour map. */
  tint: { key: "g_vColorTint1", default: [1, 1, 1] as [number, number, number] },
  /** `g_flSelfIllumScale1` behind `F_SELF_ILLUM 1`. */
  glowScale: { key: "g_flSelfIllumScale1", default: 0, min: 0, max: 10, step: 0.1 },
  /** `g_vSelfIllumTint1`. */
  glowTint: { key: "g_vSelfIllumTint1", default: [1, 1, 1] as [number, number, number] },
  /** `g_vSolidOutlineTint` behind `F_SOLID_COLOR_OUTLINE 1`. */
  outlineColor: { key: "g_vSolidOutlineTint", default: [0.1, 0.1, 0.1] as [number, number, number] },
  /** `g_flOverrideNprOutlineThickness` behind `F_OVERRIDE_NPR_OUTLINE 1`. */
  outlineThickness: { key: "g_flOverrideNprOutlineThickness", default: 0.2, min: 0, max: 2, step: 0.05 },
} as const;

/** Does a look carry anything the compile should write? */
export function hasMaterialLook(look: HeroMaterialLook | null | undefined): look is HeroMaterialLook {
  return !!look && (look.tint !== undefined || look.glow !== undefined || look.outline !== undefined);
}

/** `#rrggbb` -> 0..1 channels. */
export function hexToRgb01(hex: string): [number, number, number] {
  const h = hex.replace("#", "");
  const n = parseInt(h.length === 3 ? h.split("").map((c) => c + c).join("") : h, 16);
  if (!Number.isFinite(n)) return [1, 1, 1];
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** 0..1 channels -> `#rrggbb` (for `<input type="color">`). */
export function rgb01ToHex([r, g, b]: [number, number, number]): string {
  const c = (v: number) =>
    Math.round(Math.min(1, Math.max(0, v)) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${c(r)}${c(g)}${c(b)}`;
}
