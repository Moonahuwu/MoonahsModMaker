"""Rebuild posterManifest.json regions from the maps' real UV rects.

  python curate_uv.py <rects_dir> [--matrefs <matrefs.tsv>] [--overlays <dir>] [--dry]

rects_dir holds `<map>_rects.json` files from `vpk-helper worldrects`. For every
sheet, the placed UV rects (fragments merged, partial placements folded into
their full region) become the poster list; each keeps its old id when it
overlaps an old region well enough (users' overrides reference sheet::id),
otherwise it gets the next free item_NN. Old regions no map places anywhere are
kept but flagged `unused: true` (the app hides them by default) - unless they
sit inside a placed area, which shows them in game too: those get
`partOf: <placed id>` instead. Placed regions carry `tints`: the colours the
maps draw them in (each overlay placement has its own draw-call tint; the
white graffiti sheets are only ever seen coloured). alphaCoverage is
recomputed from the sheet's trans mask.

--matrefs (`vpk-helper matrefs <pak> out.tsv`): every material that samples a
sheet's colour texture joins the sheet, so the compile rebuilds all of them
and their placements count. The illuminated signs ship one sheet under
posters_illum + blue/orange/purple/yellow/tintable variants; with only the
first listed, a replacement changed one colour and left the rest vanilla.
"""
import json, os, sys
from PIL import Image
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from uv_rects import load_maps, sheet_rects, add_counts, MANIFEST, TEX_DIR

# Sheets the maps use that the manifest never had (paintable = has a color png).
EXTRA_SHEETS = [
    {"id": "signs_bodega01a", "category": "signage", "curated": False,
     "materials": ["materials/overlays/signs_bodega01a.vmat"],
     "colorTexture": "signs_bodega01a_color.png", "transTexture": "signs_bodega01a_93bba988_trans.png",
     "width": 2048, "height": 2048, "posters": []},
    # 2026-10-04: sheets the rebuilt Midtown places that the app never offered
    # (found by diffing worldrects' placed materials against the manifest).
    # Only sheets with a real COLOR texture - the mask-only ones (sigil_*,
    # ritual_circle_a, subway_signage, chinatown_signs_02/03: constant colour +
    # a translucency mask) cannot be painted by the colour-compositing compile.
    {"id": "chinatown_signs_01", "category": "signage", "curated": False,
     "materials": ["materials/overlays/chinatown_signs_01.vmat"],
     "colorTexture": "chinatown_signs_01_color.png", "transTexture": "chinatown_signs_01_6b2405a9_trans.png",
     "width": 2048, "height": 2048, "posters": []},
    {"id": "signs_composite04a", "category": "signage", "curated": False,
     "materials": ["materials/overlays/signs_composite04a.vmat"],
     "colorTexture": "signs_composite04a_color.png", "transTexture": None,
     "width": 2048, "height": 2048, "posters": []},
    {"id": "signs_composite05a", "category": "signage", "curated": False,
     "materials": ["materials/overlays/signs_composite05a.vmat"],
     "colorTexture": "signs_composite05a_color.png", "transTexture": None,
     "width": 2048, "height": 2048, "posters": []},
    {"id": "signs_composite06a", "category": "signage", "curated": False,
     "materials": ["materials/overlays/signs_composite06a.vmat"],
     "colorTexture": "signs_composite06a_color.png", "transTexture": "signs_composite06a_5ed2546b_trans.png",
     "width": 2048, "height": 2048, "posters": []},
    {"id": "garage_decals", "category": "signage", "curated": False,
     "materials": ["materials/overlays/garage_decals.vmat"],
     "colorTexture": "garage_decals_color.png", "transTexture": "garage_decals_3ec19225_trans.png",
     "width": 1024, "height": 1024, "posters": []},
    {"id": "graffiti_tags_06", "category": "graffiti", "curated": False,
     "materials": ["materials/overlays/graffiti_tags_06.vmat"],
     "colorTexture": "graffiti_tags_06_color.png", "transTexture": "graffiti_tags_06_723fa8fa_trans.png",
     "width": 2048, "height": 2048, "posters": []},
    # Shown only on a PROP model (the campus banner): reached through the
    # extra-model list + skin scan (see README). Checked and NOT added: the
    # map's manifest also names theater_posters_01, campus_banner_01 / 01b and
    # signs_broadway_01, but no mesh the map loads (world nodes, referenced
    # models with every skin, map-local entity models) draws them.
    {"id": "signage/campus_banner_02", "category": "signage", "curated": False,
     "materials": ["materials/signage/campus_banner_02.vmat"],
     "colorTexture": "campus_banner_02_color.png", "transTexture": None,
     "width": 2048, "height": 512, "posters": []},
    # 2026-10-20 (Nurse Harrow update): the Midtown diner's sign sheet
    # (environment_layer shader, plain colour texture, 8 quads).
    {"id": "signage/diner_01", "category": "signage", "curated": False,
     "materials": ["materials/signage/signage_diner_01.vmat"],
     "colorTexture": "signage_diner_01_color.png", "transTexture": None,
     "width": 2048, "height": 2048, "posters": []},
]


def fold_partials(regions):
    """Drop rects that sit (>= 90%) INSIDE a clearly bigger rect - a clipped
    placement covers only part of its poster's rect and must not show up as a
    separate region. Containment-only on purpose: never unions/grows rects, so
    two real neighbours that overlap by a few pixels both survive and nothing
    can chain across the sheet."""
    rs = sorted((dict(r) for r in regions), key=lambda r: -(r['w'] * r['h']))
    keep = []
    for a in rs:
        area = a['w'] * a['h']
        host = None
        for b in keep:
            ox = min(a['x'] + a['w'], b['x'] + b['w']) - max(a['x'], b['x'])
            oy = min(a['y'] + a['h'], b['y'] + b['h']) - max(a['y'], b['y'])
            if ox > 0 and oy > 0 and ox * oy >= 0.9 * area and b['w'] * b['h'] >= 1.1 * area:
                host = b
                break
        if host:
            host['quads'] += a['quads']
            host['tints'] = add_counts(host.get('tints', {}), a.get('tints', {}))
        else:
            keep.append(a)
    return keep


def union_bands(regions, edge_eps=3):
    """Pieces of one continuous band - a wall trim whose segments each sample
    a different stretch of the same atlas row (or column) - share their
    cross-axis extent and overlap heavily along the band. Union those. Two
    real neighbours never overlap by more than a rounding pixel, so the 25%
    overlap requirement keeps them apart."""
    rs = [dict(r) for r in regions]
    changed = True
    while changed:
        changed = False
        out = []
        while rs:
            a = rs.pop()
            hit = None
            for b in out:
                same_row = abs(a['y'] - b['y']) <= edge_eps and abs(a['y'] + a['h'] - b['y'] - b['h']) <= edge_eps
                same_col = abs(a['x'] - b['x']) <= edge_eps and abs(a['x'] + a['w'] - b['x'] - b['w']) <= edge_eps
                ox = min(a['x'] + a['w'], b['x'] + b['w']) - max(a['x'], b['x'])
                oy = min(a['y'] + a['h'], b['y'] + b['h']) - max(a['y'], b['y'])
                if (same_row and ox >= 0.25 * min(a['w'], b['w'])) or (same_col and oy >= 0.25 * min(a['h'], b['h'])):
                    hit = b
                    break
            if hit:
                x0 = min(a['x'], hit['x']); y0 = min(a['y'], hit['y'])
                x1 = max(a['x'] + a['w'], hit['x'] + hit['w']); y1 = max(a['y'] + a['h'], hit['y'] + hit['h'])
                hit.update(x=x0, y=y0, w=x1 - x0, h=y1 - y0, quads=hit['quads'] + a['quads'],
                           tints=add_counts(hit.get('tints', {}), a.get('tints', {})))
                changed = True
            else:
                out.append(a)
        rs = out
    return rs


def iou(a, b):
    ox = min(a['x'] + a['w'], b['x'] + b['w']) - max(a['x'], b['x'])
    oy = min(a['y'] + a['h'], b['y'] + b['h']) - max(a['y'], b['y'])
    if ox <= 0 or oy <= 0:
        return 0.0
    inter = ox * oy
    return inter / (a['w'] * a['h'] + b['w'] * b['h'] - inter)


def tint_list(counts):
    """A region's in-game colours, most placements first. None when every
    placement is plain white: nothing to tell the user then."""
    if not counts:
        return None
    def near_white(h):
        return all(int(h[i:i + 2], 16) >= 245 for i in (1, 3, 5))
    if all(near_white(h) for h in counts):
        return None
    return [h for h, _ in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))][:8]


def inside_share(inner, outer):
    """Fraction of `inner`'s area that lies inside `outer`."""
    ox = min(inner['x'] + inner['w'], outer['x'] + outer['w']) - max(inner['x'], outer['x'])
    oy = min(inner['y'] + inner['h'], outer['y'] + outer['h']) - max(inner['y'], outer['y'])
    if ox <= 0 or oy <= 0:
        return 0.0
    return ox * oy / float(inner['w'] * inner['h'])


def alpha_coverage(trans_img, r):
    if trans_img is None:
        return 1.0
    box = trans_img.crop((r['x'], r['y'], r['x'] + r['w'], r['y'] + r['h']))
    px = box.getdata()
    if len(px) == 0:
        return 1.0
    return round(sum(1 for v in px if v > 127) / len(px), 3)


def sibling_materials(matrefs_path):
    """vmat -> every other vmat that samples one of its colour textures."""
    rows = []
    for line in open(matrefs_path, encoding='utf-8'):
        if '\t' not in line:
            continue
        vmat, texs = line.rstrip('\n').split('\t', 1)
        colour = [t for t in texs.split(';') if t and not t.startswith('materials/default/')
                  and not any(k in t for k in ('_vmat_g_', 'mask', 'normal', 'rough', 'trans'))]
        rows.append((vmat, colour))
    by_tex = {}
    for vmat, colour in rows:
        for t in colour:
            by_tex.setdefault(t, set()).add(vmat)
    out = {}
    for vmat, colour in rows:
        sib = set()
        for t in colour:
            sib |= by_tex.get(t, set())
        sib.discard(vmat)
        if sib:
            out[vmat.lower()] = sorted(sib)
    return out


def main():
    rects_dir = sys.argv[1]
    dry = '--dry' in sys.argv
    overlays = sys.argv[sys.argv.index('--overlays') + 1] if '--overlays' in sys.argv else None
    if overlays:
        os.makedirs(overlays, exist_ok=True)
    uv = load_maps(rects_dir)
    man = json.load(open(MANIFEST, encoding='utf-8'))
    have = {s['id'] for s in man['sheets']}
    for s in EXTRA_SHEETS:
        if s['id'] not in have:
            man['sheets'].append(s)
    if '--matrefs' in sys.argv:
        sib = sibling_materials(sys.argv[sys.argv.index('--matrefs') + 1])
        for s in man['sheets']:
            mats = list(s['materials'])
            for m in list(mats):
                for other in sib.get(m.lower(), []):
                    if other.lower() not in (x.lower() for x in mats):
                        mats.append(other)
            if len(mats) != len(s['materials']):
                print(f"{s['id']}: + {', '.join(mats[len(s['materials']):])}")
                s['materials'] = mats
    total_changed = 0; total_new = 0; total_unused = 0; total_kept = 0; total_part = 0
    for s in man['sheets']:
        regions = fold_partials(union_bands(sheet_rects(uv, s)))
        # Trim slivers (cornice lines, window details sampled from the strip
        # above a poster) are real placements but not posters: 32px floor.
        regions = [r for r in regions if min(r['w'], r['h']) >= 32]
        trans_img = None
        tp = os.path.join(TEX_DIR, (s.get('transTexture') or '').replace('/', os.sep))
        if s.get('transTexture') and os.path.exists(tp):
            trans_img = Image.open(tp).convert('L')
        old = list(s['posters'])
        used_old = set()
        new_posters = []
        # Greedy best-IoU matching, highest first.
        pairs = sorted(((iou(r, o), i, j) for i, r in enumerate(regions) for j, o in enumerate(old)), reverse=True)
        match = {}
        for score, i, j in pairs:
            if score < 0.5 or i in match or j in used_old:
                continue
            match[i] = j
            used_old.add(j)
        nums = [int(o['id'][5:]) for o in old if o['id'].startswith('item_') and o['id'][5:].isdigit()]
        next_n = (max(nums) + 1) if nums else 0
        for i, r in enumerate(regions):
            rect = {'x': r['x'], 'y': r['y'], 'w': r['w'], 'h': r['h']}
            if i in match:
                o = old[match[i]]
                changed = (o['x'], o['y'], o['w'], o['h']) != (rect['x'], rect['y'], rect['w'], rect['h'])
                total_changed += changed
                total_kept += (not changed)
                p = dict(o)
                p.update(rect)
                p['alphaCoverage'] = alpha_coverage(trans_img, rect)
                p['placements'] = r['quads']
                p.pop('unused', None)
                p.pop('partOf', None)
            else:
                total_new += 1
                p = {'id': f'item_{next_n:02d}', **rect,
                     'alphaCoverage': alpha_coverage(trans_img, rect), 'placements': r['quads']}
                next_n += 1
            tl = tint_list(r.get('tints'))
            if tl:
                p['tints'] = tl
            else:
                p.pop('tints', None)
            new_posters.append(p)
        placed_now = list(new_posters)
        for j, o in enumerate(old):
            if j not in used_old:
                p = dict(o)
                p.pop('placements', None)
                p.pop('tints', None)
                p.pop('partOf', None)
                # A region no quad samples on its own can still be ON the map:
                # it sits inside a bigger placed area (one tag of a composite
                # sheet, one sign of a strip). Painting it changes what you see
                # in game, so it is not "unused" (2026-11-27 report: "a lot of
                # supposed unused artwork is currently being used").
                host = max(placed_now, key=lambda h: inside_share(o, h), default=None)
                if host is not None and inside_share(o, host) >= 0.5:
                    p.pop('unused', None)
                    p['partOf'] = host['id']
                    p['placements'] = host.get('placements', 1)
                    if host.get('tints'):
                        p['tints'] = host['tints']
                    total_part += 1
                else:
                    p['unused'] = True
                    total_unused += 1
                new_posters.append(p)
        new_posters.sort(key=lambda p: (p.get('unused', False), p['y'], p['x']))
        s['posters'] = new_posters
        print(f"{s['category']:10} {s['id']:38} regions={len(regions):3} (kept-id {len(match):3}, new {len(regions) - len(match):3})  unused-old {len(old) - len(used_old):3}")
        if overlays:
            from PIL import ImageDraw, ImageFont
            try:
                font = ImageFont.truetype("arial.ttf", 20)
            except Exception:
                font = ImageFont.load_default()
            cp = os.path.join(TEX_DIR, s['colorTexture'].replace('/', os.sep))
            if os.path.exists(cp):
                im = Image.open(cp).convert('RGBA')
                d = ImageDraw.Draw(im)
                for p in new_posters:
                    un = p.get('unused', False)
                    col = (120, 120, 120, 255) if un else (60, 255, 90, 255)
                    d.rectangle([p['x'], p['y'], p['x'] + p['w'] - 1, p['y'] + p['h'] - 1], outline=col, width=2 if un else 4)
                    d.text((p['x'] + 6, p['y'] + 4), p['id'] + (' (unused)' if un else ''), fill=col, font=font, stroke_width=2, stroke_fill=(0, 0, 0, 255))
                sc = 1200 / max(im.size)
                im = im.resize((int(im.size[0] * sc), int(im.size[1] * sc)), Image.LANCZOS)
                im.convert('RGB').save(os.path.join(overlays, f"{s['category']}__{s['id'].replace('/', '__')}.jpg"), quality=82)
    man['version'] = 2
    print(f"\nTOTAL regions kept-as-is {total_kept}, rect-changed {total_changed}, new {total_new}, "
          f"inside-a-placed-area {total_part}, old-unused {total_unused}")
    if not dry:
        with open(MANIFEST, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(man, f, indent=1)
            f.write('\n')
        print('wrote', MANIFEST)


if __name__ == '__main__':
    main()
