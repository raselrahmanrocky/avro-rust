# The `.avroskin` skin format

The Top Bar is skinnable. A skin is **one file** with the extension `.avroskin`, and there are two
formats behind that one extension:

| Format | What it is | Status |
| --- | --- | --- |
| **Vector** | a valid SVG document whose layout manifest lives in `<metadata>` | new; preferred |
| **Legacy v5** | the Delphi format: XML root `<Layout>`, base64 BMP images | compatibility path |

The format is detected by **content**, never by extension or by file name: a user may drop either
kind into the skin directory and the bar picks the right reader. Nothing converts one format to the
other, and no code path writes one format over the other (see §7.3).

This document is the normative spec. It is written before the parser on purpose: `skin check`
(§8.2) enforces it, `skin diff` (§8.3) proves the pixels, and the headless raster tests in
`crates/avro-ui` (`crates/avro-ui/src/skin/`) are written against it.

Everything below marked **measured** was read from the files on disk, not assumed. The evidence is:
the twelve shipped `.avroskin` files (the eleven names in
[topbar_state.rs](../crates/avro-ui/src/topbar_state.rs) plus `Default (Classic)`), and the 31
reference rasters in `crates/avro-ui/ui/images/wmp11/`.
All twelve are legacy v5 in content. Four of them (`Avro Flat`) use the older `<Skin>` root, which
the version node settles (§6.1); the root element's name is not authoritative.

---

## 1. Terms

- **Sheet canvas** — the SVG document's own coordinate space, in pixels, origin top-left.
- **Asset** — one declared rectangle of the sheet canvas, rendered on its own.
- **Button** — one of the bar's nine semantic controls (§3.3).
- **Tile** — an asset that is a complete, pre-composited picture of a control in one state. The
  legacy format has nothing else; `trace` emits nothing else.

The bar is drawn at the sheet canvas's origin: `<avro:background>` must be `0,0,<bar w>,<bar h>`, so
a button's canvas coordinates are also its offset inside the bar. A skin may leave the rest of the
canvas empty, and a traced skin fills exactly the bar.

Rectangles are always written `x,y,w,h`, in sheet canvas pixels, origin top-left, no units.

---

## 2. Identification (`sniff`)

`sniff(bytes) -> Result<SkinFormat, SkinError>` runs before any reader, in this order:

```
1. If the file is larger than max_bytes (default 4 MiB), refuse: TooLarge.
2. Refuse a DTD (<!DOCTYPE ...>).
3. Skip a UTF-8 BOM (EF BB BF), then ASCII whitespace, XML comments (<!-- ... -->) and
   processing instructions (<? ... ?>) — repeatedly, in any order. Then read the first
   element's name. No root element at all -> NotASkin.
4. root svg:
     parse from the root; <metadata> holds an <avro:skin>?  yes -> Vector
                                                            no  -> MissingManifest
   any other root element:
     parse from the root; read <AvroKeyboardVersion>, trimmed, any depth:
           "5"                            -> LegacyV5
           "4"                            -> UnsupportedVersion("4")
           missing / anything else        -> UnsupportedVersion(<value|"none">)
   a document that does not parse          -> Malformed
```

Rules:

- **The version node is authoritative for legacy, not the root element's name.** That is what the
  original reads: `clsSkinLayoutConverter.NeedConversion` converts on `'4'` and keeps `'5'`, and
  `SkinLoader.LoadSkin` refuses anything that is not `'5'`; neither looks at the root. Measured, and
  the reason the rule is written this way: four of the twelve shipped files (`Avro Flat`, all four
  variants) are `<Skin>`-rooted documents with `AvroKeyboardVersion` = 5 and the full v5 node set.
  Keying on the root name rejects four skins the original draws today.
- **A legacy v4 document is never fed to the v5 reader.** It is detected from its version node, and
  the message names the version rather than complaining about a missing node: the user's problem is
  "this skin is too old", and that is what they must be told. The original converts v4 to v5;
  converting is a non-goal here (§16 of the brief), so v4 is refused.
- **An SVG without the manifest is not a skin** (`MissingManifest`), not a vector skin with an
  empty layout: there is no way to know where a button goes.
- **A DTD is refused** (`<!DOCTYPE ...>` before the root): a skin carries no entities and no
  external subsets, and accepting them would mean accepting a parser attack surface for no gain.
  The packer (§8.1) never writes one; an Inkscape-exported SVG that has one must be re-saved
  without it. *This is stricter than SVG itself, deliberately.*
- **The vector reader does not read `AvroKeyboardVersion`.** That element belongs to the legacy
  format and appears nowhere in the vector manifest; a vector skin that carries one has an unknown
  element and is refused by §3.6.
- The root element's name is read from raw bytes, so a file with a broken encoding still identifies
  as "not a skin" rather than as a decode error. Both branches then parse the document from the root
  element onwards — a declaration preceded by whitespace, which is invalid XML that editors do
  produce, is read anyway — and a document that will not parse is `Malformed`, which is a different
  sentence from "not a skin".

---

## 3. The vector format

### 3.1 Document shape

The file is a normal SVG document, so it opens in a browser and in Inkscape with the colours the
author drew. The manifest is a foreign-namespace child of `<metadata>`, which SVG 1.1/2 permits and
every renderer ignores:

```xml
<svg xmlns="http://www.w3.org/2000/svg"
     xmlns:avro="urn:avro:skin"
     width="1024" height="512" viewBox="0 0 1024 512">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:name>Default</avro:name>
      <avro:designer>OmicronLab</avro:designer>
      <avro:comment>Based on the WMP 11 interface</avro:comment>

      <avro:bar width="285" height="30">
        <avro:background rect="0,0,285,30"/>
      </avro:bar>

      <avro:button id="avro-icon" x="3" y="0" w="30" h="30"
                   hit="0,0,36,30"
                   normal="0,32,30,30" over="32,32,30,30" down="64,32,30,30"/>
      <!-- ... 8 more buttons ... -->

      <avro:mode id="keyboard-mode" x="35" y="0" w="55" h="22">
        <!-- (1) whole-tile states: used first, and the only form `trace` emits -->
        <avro:state state="normal" label="English" rect="0,0,55,22"/>
        <avro:state state="over"   label="English" rect="56,0,55,22"/>
        <avro:state state="down"   label="English" rect="112,0,55,22"/>
        <avro:state state="normal" label="বাংলা"   rect="0,24,55,22"/>
        <!-- (2) layered fallback for hand-authored skins -->
        <avro:plate state="normal" rect="..."/>
        <avro:plate state="over"   rect="..."/>
        <avro:plate state="down"   rect="..."/>
        <avro:label align="center" valign="middle"
                    family="Nirmala UI" size="11.5" weight="700" color="#f4f8ff">
          <avro:glyphs text="English" rect="..."/>
          <avro:glyphs text="বাংলা"   rect="..."/>
        </avro:label>
      </avro:mode>

      <avro:preview rect="0,480,285,30"/>
    </avro:skin>
  </metadata>
  <!-- defs + artwork; every declared rect addresses this canvas -->
</svg>
```

Root `<svg>` requirements:

- The element's namespace is `http://www.w3.org/2000/svg`.
- `width` and `height` are integers, plain or with a `px` suffix. A unit that depends on resolution
  (`%`, `mm`, `em`, …) is an error: the canvas would not be a fixed number of pixels, and every rect
  in the manifest addresses this canvas.
- `viewBox` is either absent (the canvas is `width × height`) or exactly `0 0 <width> <height>`.
  Any other `viewBox` scales the artwork, which breaks the determinism contract in §4.
- The canvas is at most `max_canvas` (default 4096 × 4096) in each dimension.

The manifest:

- Exactly one `<avro:skin>` exists in the document, and it is a child of a `<metadata>` element that
  is a child of the root `<svg>`. Zero manifests is `MissingManifest` ("this SVG is not a skin");
  more than one is `DuplicateManifest`.
- The prefix is not significant: what matters is that the element's namespace is `urn:avro:skin`.
  `xmlns:avro` is a convenience, not a requirement.
- Other children of `<metadata>` in foreign namespaces (`<rdf:RDF>`, Inkscape's metadata) are
  ignored. They are not part of the format and must not break it.
- `format` must be `svg`; `version` must be `1`. A future version is refused with
  `UnsupportedVersion` rather than half-read.

The error names used in this document (`NotASkin`, `UnsupportedVersion`, `MissingManifest`,
`DuplicateManifest`, `TooLarge`, …) are the spec's vocabulary; `SkinError` in Phase 2 implements
them one-for-one, so a message in a report, a test and a user's face all say the same thing.

### 3.2 Manifest elements

Every element and attribute below is in the `urn:avro:skin` namespace. **An unknown `avro:*`
element or attribute in the manifest is an error, not a warning**: a typo must not silently drop a
button.

| Element | Attributes | Required | Meaning |
| --- | --- | --- | --- |
| `avro:skin` | `format="svg"`, `version="1"` | yes | the manifest root |
| `avro:name` | — (text content) | no | display name; empty or absent means the file stem (§7.1) |
| `avro:designer` | — (text content) | no | shown in the skin picker |
| `avro:comment` | — (text content) | no | shown in the skin picker |
| `avro:bar` | `width`, `height` | yes | the bar's logical size |
| `avro:background` | `rect` | no | the bar's backdrop; absent means a transparent bar |
| `avro:button` | `id`, `x`, `y`, `w`, `h`, `normal`, `over`, `down`, `hit` | `id x y w h normal` | one of the non-mode buttons |
| `avro:mode` | `id`, `x`, `y`, `w`, `h` | yes | the keyboard-mode button |
| `avro:state` | `state`, `label`, `rect` | — | a whole tile for one state **and** label |
| `avro:plate` | `state`, `rect` | — | a plate for one state, no text |
| `avro:label` | `align`, `valign`, `family`, `size`, `weight`, `color` | no | the live-text style |
| `avro:glyphs` | `text`, `rect` | — | per-string outline art, drawn over a plate |
| `avro:preview` | `rect` | no | the rectangle the skin picker shows |

`avro:button` is empty: it has no child elements. `avro:bar` contains only `avro:background`.
`avro:mode` contains only `avro:label`, `avro:plate` and `avro:state`. `avro:label` contains only
`avro:glyphs`. Anything else is an error.

Sizes:

- `avro:bar` `width`/`height` are integers ≥ 1 and ≤ the canvas size.
- `avro:background`'s rect must be exactly `0,0,<bar width>,<bar height>` — it is the bar's
  backdrop, not an arbitrary picture.
- `avro:preview`'s rect is any rectangle inside the canvas with `w`,`h` ≥ 1. Its size is free
  because a picker thumbnail may be a crop or the whole sheet.
- Every rect inside `avro:button` and `avro:mode` (`normal`, `over`, `down`, `state`, `plate`,
  `glyphs`) must be **exactly the element's `w`×`h`**. The renderer therefore never aligns or
  offsets an asset: each one is a complete picture of the control at the control's size. This is
  what makes `skin diff` a per-asset byte comparison and what keeps a traced skin bit-exact.

### 3.3 The nine button ids

The ids are semantic: the bar's behaviour is bound to them, and a skin may move them but not rename
them or omit them.

| id | Kind | Draw rect in the default skin | Bar action |
| --- | --- | --- | --- |
| `avro-icon` | `avro:button` | 30×30 at (3, 0) | drag; left click opens the main menu |
| `keyboard-mode` | `avro:mode` | 55×22 at (35, 0) | toggles English/বাংলা |
| `keyboard-layout` | `avro:button` | 55×8 at (35, 22) | opens the layout menu |
| `layout-viewer` | `avro:button` | 30×30 at (92, 0) | opens the Layout Viewer |
| `avro-mouse` | `avro:button` | 30×30 at (124, 0) | opens Avro Mouse |
| `tools` | `avro:button` | 30×30 at (156, 0) | opens the tools menu |
| `web` | `avro:button` | 30×30 at (188, 0) | opens the web menu |
| `help` | `avro:button` | 30×30 at (220, 0) | opens the help menu |
| `exit` | `avro:button` | 30×30 at (252, 0) | opens the exit menu |

Every id appears **exactly once** in a manifest. `keyboard-mode` uses `<avro:mode>`; the other
eight use `<avro:button>`. `keyboard-layout` is the chevron strip under the mode label.

The geometry of the **default** skin, reproduced from the legacy `Default (Classic)` file exactly:

```
bar            285 x 30
avro-icon       30x30  at (3, 0)
keyboard-mode   55x22  at (35, 0)      label box
keyboard-layout 55x8   at (35, 22)     chevron
layout-viewer   30x30  at (92, 0)
avro-mouse      30x30  at (124, 0)
tools           30x30  at (156, 0)
web             30x30  at (188, 0)
help            30x30  at (220, 0)
exit            30x30  at (252, 0)
```

**Those numbers are the default skin's, not the format's.** Measured across the twelve shipped
skins, the bar ranges from 248×28 (`Avro Classic`, `iAvro`) to 339×29 (`Avro Vista`), and the
button boxes vary with it: `Aero7 dark` is 310×31 with 31×31 icons and an 18×31 chevron; `Avro
Vista` is 339×29 with 26×27 and 28×29 boxes. A reader, a renderer and the bar must all take
geometry from the skin and none of them may assume 285×30 or a 55×8 chevron.

### 3.4 `hit` — the hit rectangle

`hit` is optional. When absent, the hit rectangle is the draw rect: that is the rule, not a
coincidence of the numbers.

When present it overrides the hit rectangle, and it exists for one reason: the original bar gives
`avro-icon` a 36 px menu gutter. The emblem's artwork is 30×30 at `x=3`, and its clickable area is
the original's `0,0,36,30`, which also overlaps the mode button's first pixel column. That is a
deliberate exception in the original, not a typo, so the default skin declares it as data:

```xml
<avro:button id="avro-icon" x="3" y="0" w="30" h="30" hit="0,0,36,30" .../>
```

Rules for `hit`:

- `x`,`y` may be outside the draw rect; `w`,`h` ≥ 1; the rect must lie inside the bar.
- The bar hit-tests with the **declared** rect and draws with the draw rect, from the same values.
- A `hit` equal to the draw rect is redundant and allowed; nothing warns about it.
- The 36 px gutter is **not** hard-coded anywhere in the bar. If a skin omits `hit`, the emblem's
  clickable area is its artwork — a narrower target, but the skin's choice.

### 3.5 The mode button

The keyboard-mode button is the one control whose picture depends on a runtime string
(`English` / `বাংলা`, eventually `ANSI`; see §9). A static SVG cannot change text, so the manifest
says how to resolve it.

**Resolution order — the first match wins:**

1. an `<avro:state state="<current>" label="<exact string>">` tile for the current state **and** the
   current label string: a whole, pre-composited picture. This is the only form `trace` emits, and
   it is what makes a traced skin bit-exact;
2. otherwise `<avro:plate state="<current>">` + `<avro:glyphs text="<exact string>">` outlines;
3. otherwise `<avro:plate state="<current>">` + live `Text` styled by `<avro:label>`;
4. otherwise the plate alone (no text).

Notes:

- **Opaque tiles, transparent art — both are legal.** In the shipped legacy files every tile is
  fully opaque and already contains the bar background; a traced skin's tiles therefore paint over
  the bar. A hand-authored skin may use alpha instead. The renderer must not assume either, and the
  format must not require a background.
  *(Measured: none of the twelve legacy files carries an alpha channel at all — 8 bpp paletted,
  24 bpp `BI_RGB`, or 16 bpp with a zero alpha mask (§6.3) — so every shipped tile is opaque. The
  reference raster `mode-english.png` is opaque too, 1210/1210.)*
- **A legacy `Normal` tile is the control's icon over the bar, not a whole-bar crop.** Measured
  against the bar's own backdrop, a `Normal` tile differs only in its icon area — 82–267 of 900
  pixels for a 30×30 control — while `Over`/`Down` differ on essentially every pixel (1024 of 1024
  for the `Avro Flat` skins), because they carry a plate. Phase 7 therefore composites the backdrop
  and then the opaque tile per control, and needs no colour key, no alpha and no mask anywhere.
- The mode button has no rest-state plate in the **current compiled-in** artwork
  (`ui/images/mode-over.svg` / `mode-down.svg` only); the reference raster `mode-english.png` is
  text with **no** plate at rest — 136/1210 pixels differ from `background.png` at (35,0), glyphs
  only, while `mode-english-over.png` differs in 1143/1210. Rule 1 and rule 3 therefore both have
  to support a normal state with no plate: "absent" means draw the text and nothing else.
- Label matching is **exact and byte-for-byte** in UTF-8: no normalisation, no case folding, no
  trimming, no locale collation. `pack` writes the string verbatim for this reason. NFC and NFD
  spellings of the same Bengali word are different strings and will not match.
- A `<avro:state>` or `<avro:glyphs>` for a string the bar never shows (`ANSI`, a custom layout
  name) is allowed and simply never matched. It is not an error: the format is string-agnostic.
- `state` is one of `normal`, `over`, `down`; any other value is an error.
- At most one `avro:state` per `(state, label)` pair; at most one `avro:plate` per state; at most
  one `avro:glyphs` per text. Duplicates are an error (they would make the winner depend on
  document order).
- `avro:label` attribute defaults — and they are the values the bar measures today:

  | Attribute | Values | Default |
  | --- | --- | --- |
  | `align` | `start`, `center`, `end` | `center` |
  | `valign` | `top`, `middle`, `bottom` | `middle` |
  | `family` | a font family name | `Nirmala UI` |
  | `size` | a positive number, in px | `11.5` |
  | `weight` | an integer 100–900 | `700` |
  | `color` | `#rrggbb` | `#f4f8ff` |

  These describe rule 3 only. They are not used by a traced skin, and they must not be "improved"
  to some other skin's numbers: the bar draws these today and a fallback that looks different from
  the artwork it replaces is a bug.

### 3.6 What is an error

`skin check` (§8.2) and `VectorSkin::load` (Phase 3) must reject, with a message a user can act on:

| Condition | Why |
| --- | --- |
| root is not `svg`, or no `urn:avro:skin` manifest | this is an SVG, but not a skin |
| more than one `<avro:skin>` | ambiguous manifest |
| `format` ≠ `svg` or `version` ≠ `1` | a different format version |
| unknown `avro:*` element or attribute | a typo must not drop a control silently |
| unknown child of `avro:button`/`avro:bar`/`avro:mode`/`avro:label` | same |
| a missing, duplicate or unknown button id | the bar's behaviour is bound to the nine ids |
| `keyboard-mode` declared with `avro:button`, or another id with `avro:mode` | the mode is the one control with a text rule |
| `w`,`h` < 1, or a rect not equal to `w`×`h`, or a rect outside the canvas | a truncated or misplaced asset |
| `state` not one of `normal`/`over`/`down` | a value no state machine can use |
| duplicate `(state, label)`, `(state, plate)` or `text` | the winner would depend on document order |
| canvas > `max_canvas`, file > `max_bytes`, more than `max_assets` declarations | §5 |
| missing `normal` on a button | nothing to draw at rest |
| unknown element under `<avro:skin>` | a typo |

Not an error, by design: an unknown label string; `over`/`down` absent (they fall back to
`normal`); `hit` absent; `background` absent; `preview` absent; `name`/`designer`/`comment` absent
or empty.

**Not detectable by the parser, and therefore a contract:** artwork that is scaled by a
non-integer factor, rotated off the pixel grid, or anti-aliased differently from the reference. The
parser cannot see it; `skin diff` (§8.3) can. That is why the verifier and not the validator is the
gate for "pixel-perfect".

### 3.7 How the bar consumes a manifest

The format constrains the window, so these are part of the spec rather than of the Slint code:

- The root `width`/`height` are **property bindings** from `<avro:bar>`, not a `set_size` call. The
  crate has no window-size call today and this format does not introduce one; Slint applies the
  bound size before the first frame, so a skin change cannot flash at the old size.
- Every drawn element takes its `x`/`y`/`width`/`height` from the manifest, and its hit area from the
  same numbers plus `hit` (§3.4). No geometry is duplicated in the bar.
- A scale-factor change re-rasterises and pushes new `Image`s. An `Image` is never rescaled in the
  shader: that is how a pixel-exact bar goes soft on a 150 % monitor (§4).
- Rasterisation is per asset: a pixmap of exactly `w*scale × h*scale`, with a transform that maps the
  asset's rect to the origin and scales by `scale`. A 4096×4096 sheet whose bar is 285×30 never
  allocates the sheet (§4, rule 2).
- The cache lives **outside** the renderer, keyed by skin id, asset id, label, state and scale. The
  label is part of the key because the mode button's picture depends on it; the scale is part of it
  because a 1× raster must never be shown at 2×.
- The nine controls stay explicit elements with their fixed callbacks. A skin moves them; it never
  turns the bar into a repeater, because the menu wiring is per-id.
- A manifest that fails to load shows the built-in skin and a notice naming the reason. Never a
  panic, never a blank bar (§7.4).

---

## 4. Determinism contract

"Pixel-perfect" means this, and only this. Verbatim, from the task brief:

1. Rasterise at exactly the device scale factor `s`. Integer scales (1, 2, 3) use that value.
   Fractional scales render at `ceil(s)` and are filtered down by the compositor; a fractional
   render is never produced directly.
2. `usvg` DPI is 96. The sheet canvas is 1× logical pixels. No sub-pixel translation: the transform
   that maps a rect `(x, y)` to `(0, 0)` is integer-valued.
3. sRGB only. No colour profiles, no `color-interpolation-filters` tricks in shipped skins.
4. Anti-aliasing is on and deterministic for a pinned `resvg`/`usvg`/`tiny-skia` version. **Any
   version bump of those crates must fail the golden tests** — that is intentional; the artwork is
   only "pixel-perfect" for a known rasteriser.
5. At 1×, an asset whose every edge is axis-aligned and integer-valued must diff to **0** against
   its reference. Anything else is a bug in the artwork or in the transform, not a rendering
   excuse.
6. Output is premultiplied RGBA8 (`tiny-skia` native), handed to Slint via
   `Image::from_rgba8_premultiplied`. No extra colour conversion anywhere.
7. Slint draws the image into an element of exactly the asset's logical size, so CPU pixels map 1:1
   to device pixels at every integer scale. Never let Slint resize an asset by a non-integer factor.

What the verifier enforces, in code: rule 4 is a compile-time constant asserting the three versions
(a `cargo update` that changes them fails the test with a message saying why); rule 5 and rule 6 are
the golden-raster comparison in `crates/avro-ui/tests/` (max channel delta 0 at 1×, alpha spot
check); rule 1 and rule 7 are the scale test (2× is exactly twice as big; no duplicated or dropped
row or column); rule 2 is the per-asset transform, which is why `render()` takes the asset rect
rather than the sheet.

Pinned versions today (measured from `Cargo.lock`, reached through `slint-build`'s build
dependency): `resvg 0.47.0`, `usvg 0.47.0`, `tiny-skia 0.12.0`. A second `tiny-skia 0.11.4` entry
belongs to `sctk-adwaita` on Linux only and is unreachable here; it is not part of this contract.

---

## 5. Security limits

Defaults of `Limits`, injectable in tests:

| Limit | Default | Rationale |
| --- | --- | --- |
| `max_canvas` | 4096 × 4096 | a skin sheet larger than a 4K frame has no use; bounds the parse |
| `max_bytes` | 4 MiB (4 × 1024 × 1024) | checked before parsing |
| `max_assets` | 64 | a maximal skin declares 37: 24 button states + 6 mode tiles + 3 plates + 2 glyphs + background + preview |
| `max_use_depth` | 32 | `<use>` chains; deeper is a cycle by another name |
| rect `w`,`h` | ≥ 1 | a zero-sized asset is a division and a data error |
| rect bounds | inside the canvas | otherwise the asset is clipped, silently |

Hard rules:

- The SVG is parsed with `usvg::Options { resources_dir: None, .. }`: no external file, no network,
  no font loading. A skin is self-contained; if it needs a resource it must inline it.
- The manifest pass runs **before** `usvg`, and that order is the security property: with
  `resources_dir: None`, `usvg` silently *skips* an external `<image href>` and renders the rest, so
  a successful render proves nothing about self-containment. Only our own refusal does, and only our
  own message names the href.
- Reject `<script>`, `<foreignObject>`, and `<text>`/`<tspan>` **anywhere in the document** (text is
  metadata in this format, see §3.5 — a `<text>` element would be a second, invisible label that
  `skin diff` cannot see).
- Reject any `<image href>` that is not a `data:` URI or a document fragment (`#id`).
- Reject `<use>` chains deeper than `max_use_depth` and any cyclic reference, including a cycle
  through `<symbol>`/`<pattern>`/`<clipPath>` indirection.
- Reject a document whose root is not `svg` with an `avro:skin` manifest. There is no
  "layout-only SVG": a skin that draws nothing is a skin the user cannot see, and guessing a layout
  from a bare SVG is how a bar loses its buttons.
- No DTD (§2).

---

## 6. Legacy v5 — the compatibility path

A legacy skin is XML with base64 BMP images in text nodes. The reader lives in
`crates/avro-ui/src/skin/legacy.rs`, uses no Slint and no image crate, and exists so the shipped
eleven keep working unchanged.

### 6.1 Identification

- **The version node decides, and the root element's name does not.** Measured: eight of the twelve
  shipped files have a `<Layout>` root and four (all `Avro Flat` variants) have a `<Skin>` root —
  and **all twelve** declare `AvroKeyboardVersion` = `5` with the full v5 node set. The original
  never inspects the root (`clsSkinLayoutConverter.NeedConversion` converts on `'4'` and keeps
  `'5'`; `SkinLoader.LoadSkin` refuses anything that is not `'5'`), so this reader must not either.
  Keying on the root rejects four skins the original draws today.
- `<AvroKeyboardVersion>` is `5` after trimming, CDATA accepted. `4` is refused with its version in
  the message (the original converts it; converting is a non-goal, §16 of the brief). A document
  with no version node at all is refused as `UnsupportedVersion("none")`, because "no version" is
  not "5" — which is exactly what `SkinLoader.LoadSkin` concludes.
- All eleven names in `SKIN_NAMES` are usable through this path: measured, the shipped set contains
  every one of them (`Avro Flat (Cyan)` in the table versus the file's `Avro Flat (cyan)` — the ids
  differ only by case, which is the file's spelling and is kept, §7.1).
- The document may begin with an XML declaration; the shipped files do. No BOM (measured).

### 6.2 Nodes

Text nodes are read by name, in any order, and trimmed. The shipped files wrap the free-text values
in `<![CDATA[…]]>`; a reader must accept both CDATA and plain text, and must take CDATA content
literally. That last part is not pedantry: `Avro Classic`'s `DesignerComment` contains the four
characters `&amp;` *inside* its CDATA, which XML leaves undecoded, so the picker shows them as
written.

| Node | Type | Required | Meaning |
| --- | --- | --- | --- |
| `AvroKeyboardVersion` | integer | yes | must be `5` |
| `SkinName` | text | no | display name; may be empty — then use the file stem |
| `SkinVersion` | text | no | the skin's own version (`1.0`, `2.0`); informational |
| `DesignerName` | text | no | picker metadata |
| `DesignerComment` | text | no | picker metadata |
| `Preview` | image | no | a whole-bar BMP for the picker |
| `TopBarWidth` | integer | yes | bar width |
| `TopBarHeight` | integer | yes | bar height |
| `TopBarMain` | image | **yes** | the bar background; bar-sized |
| `<Id>Added` | `0`/`1` | no | `0` means the control does not exist in this skin |
| `<Id>Normal`,`<Id>Over`,`<Id>Down` | image | `Normal` yes | the states; missing `Over`/`Down` reuse `Normal` |
| `<Id>Left`,`<Id>Top`,`<Id>Width`,`<Id>Height` | integer | yes | the control's rect |

`<Id>` is the Delphi name of each of the nine ids, and this is the whole mapping:

| Format id | Legacy prefix |
| --- | --- |
| `avro-icon` | `AvroIcon` |
| `keyboard-mode` | `KeyboardMode` (tiles under `KeyboardModeEnglish*` / `KeyboardModeBangla*`) |
| `keyboard-layout` | `KeyboardLayout` |
| `layout-viewer` | `LayoutViewer` |
| `avro-mouse` | `AvroMouse` |
| `tools` | `Tools` |
| `web` | `Web` |
| `help` | `Help` |
| `exit` | `Exit` |

`keyboard-mode` has one geometry (`KeyboardModeLeft/Top/Width/Height`) and **six** tiles:
`KeyboardModeEnglish{Normal,Over,Down}` and `KeyboardModeBangla{Normal,Over,Down}`. The legacy
format has no label string: the words are baked into the pixels. `trace` (§8.4) maps the two node
groups to the runtime strings `English` and `বাংলা`.

Measured: all twelve shipped files carry all 32 image nodes, all `*Added` = 1, and every image's
pixel size equals its declared rect. `TopBarMain` and `Preview` are both exactly bar-sized. So the
"missing state" and "`Added` = 0" paths below are for third-party skins and for the hand-written
fixture, not for the twelve shipped ones.

### 6.3 Images: base64 BMP

Each image node's content is standard base64 with line breaks and indentation; strip **all**
whitespace before decoding. The decoded bytes must start with `BM`.

Supported flavours, and this is a **measured** matrix, not an assumption:

| Flavour | Header | Seen in |
| --- | --- | --- |
| 8 bpp, `BI_RGB`, 256-entry palette | `biSize` 40, `bfOffBits` 1078 | 6 of 12 files, including `Default (Classic)` — **the parity oracle** |
| 24 bpp, `BI_RGB`, no palette | `bfOffBits` 54 | 5 files (`Avro Flat` ×4, `Avro Royal`); also `Preview` in `Default (Classic)` |
| 16 bpp, `BI_BITFIELDS` (compression 3), RGB555 | three masks at offset 54, `bfOffBits` 66 | `Aero7 dark` — 16 bpp and 24 bpp **mixed in one file** |
| 32 bpp, `BI_RGB` | `bfOffBits` 54 | **none of the twelve**; supported because the format allows it and third-party skins use it |

So the reader must handle 8, 16, 24 and 32 bpp. A reader that implements only 24/32 bpp refuses the
oracle and 7 of the 12 shipped skins (6 are 8 bpp throughout; `Aero7 dark` is 16 bpp for most of its
nodes) — this is why the matrix is in the spec.
The four 24 bpp `Avro Flat` files reach this reader like every other one: they are ordinary v5
documents whose root happens to be `<Skin>` (§6.1).

Header rules:

- `BITMAPINFOHEADER` (`biSize` = 40). Older/newer header variants are refused by name.
- Bottom-up (`biHeight` > 0) only. **No shipped image is top-down**, and a top-down file is refused
  rather than guessed at: a decoder that gets the direction wrong renders every tile upside down while
  still producing a plausible picture.
- `biPlanes` = 1; rows are padded to a 4-byte boundary (`stride = ((w × bpp + 31) / 32) × 4`).
- `biCompression`: `0` (`BI_RGB`) and `3` (`BI_BITFIELDS`) are implemented. Any other mode is refused
  **by name** — `BI_RLE8`, `BI_RLE4`, `BI_JPEG`, `BI_PNG`, … — because a wrong guess is a corrupt
  picture, and a named refusal is a fixable message.
- For `BI_BITFIELDS`, read the masks from the header (three DWORDs at offset 54 for a 40-byte
  header), shift and scale each channel to 8 bits. A zero mask on R/G/B is an error, and so is a mask
  that is not a contiguous run of bits. **The masks are read, never assumed:** `Aero7 dark` is 5-5-5
  (`0x7C00/0x03E0/0x001F`), and a decoder that hard-coded 5-6-5 would render it with a green cast.
- For 8 bpp, the 256 palette entries are `B,G,R,reserved`. **The fourth byte is reserved and is `0`
  in every shipped file** (measured). It is not alpha. Treating it as alpha blanks the whole skin —
  and since it is uniformly zero, the symptom is "the bar is invisible", not "the colours are
  wrong". Ignore it.

**The alpha rule: there is no alpha in this format.** `TBitmap.AlphaFormat` defaults to `afIgnored`
and `SkinLoader.pas` never sets it, so VCL drew every image opaquely:

- 32 bpp `BI_RGB` → **alpha is always 255; the fourth byte is not read**, whether it is all zero or
  mixed. An earlier draft honoured a mixed plane, which was wrong: it would make a bar invisible on a
  skin the original drew.
- 8/16/24 bpp → opaque; there is no alpha channel at all.
- `BI_ALPHABITFIELDS` is the only mode that carries alpha, no skin uses it, and it is **refused by
  name** rather than half-implemented.

Measured: none of the twelve shipped files contains a 32 bpp image, so this rule is proven by the
unit-test fixture, not by the shipped set.

**16 bpp is our convention, not a proven parity.** A 5-bit channel is widened to 8 by **bit
replication** (`vvvvv` → `vvvvv vvv`), which is what GDI's 5-5-5 path does; GDI may round
differently at the half-way values, and only `Aero7 dark` uses 16 bpp at all. Its parity with the
original is therefore "decoded", not "proven".

### 6.4 What the reader returns

`LegacySkin` carries `name`, `designer`, `comment`, `bar`, `buttons`, `preview` and the state images,
and its geometry uses the **same** `Rect` and `ButtonDecl` shapes as the vector manifest, so Phase 7
draws either format through one path. Measured against all twelve shipped files: each loads with nine
buttons and 31 pictures (24 button states, six mode tiles, one backdrop), and its bar ranges from
248×28 (`Avro Classic`, `iAvro`) to 339×29 (`Avro Vista`).

- **`<Name>Added` = 0 means the control does not exist.** It produces no `ButtonDecl`, so the bar
  neither draws nor hit-tests it, and its art nodes may be absent. An absent flag means "present":
  a file that omits one is not asking for a control to disappear.
- **A missing `normal` for a present control is a hard error**, naming the node. A missing
  `over`/`down` reuses `normal`.
- **An art node's pixels must equal the control's declared `Width`×`Height`.** The error names both
  sizes: a skin with a misplaced tile is not a skin that degrades well, it is a skin whose author
  needs the message.
- **`<Preview>` is accepted at any size.** Measured: all twelve ship a full-bar BMP, but the reader
  does not require that, and the bar must not resize the picture to the bar's size on the assumption
  that it fits.
- **A node that appears twice is refused**, because the winner would depend on document order.

### 6.5 Scaling and text

- **Legacy art is 1× only.** At scale > 1 it is sampled **nearest-neighbour**, so the pixels stay
  hard-edged; never bilinear. A legacy skin at 200 % is a doubled picture, which is the honest
  rendering of a bitmap format.
- **Legacy skins have no live text.** The mode label is part of the six tiles. There is no font,
  size or colour to read, and the reader must not invent one. A legacy skin therefore cannot show
  a string the author did not draw (`ANSI` included).
- Legacy tiles are opaque and carry the bar background, exactly like a traced vector skin (§3.5).

### 6.6 Degradation

Missing optional nodes degrade; the bar must still open:

- no `Preview` → no thumbnail;
- no `Over`/`Down` → reuse `Normal` for that state;
- empty `SkinName` → the file stem is the display name;
- `Added` = 0 → the control does not exist: the bar draws nothing at its rect and **does not
  hit-test it**, so the click falls through to the bar's drag area instead of a dead button.

Hard errors, with no fallback inside the file:

- a wrong or missing `AvroKeyboardVersion`;
- a missing or zero-sized `TopBarMain`;
- `TopBarWidth`/`TopBarHeight` missing, zero or over `max_canvas`;
- an image that fails to decode, or whose size disagrees with its declared rect;
- a rect outside the bar.

The last two are hard because a skin with a misplaced button is not a skin that "degrades well"; it
is a skin whose author needs the error. `skin check` names the node.

---

## 7. Identity, files and discovery

### 7.1 One file, one skin

- **The id is the file stem.** `Default (Classic).avroskin` has the id `Default (Classic)`. Two
  files in one directory cannot share a stem, on Windows not even by case.
- **The display name comes from the file**, `<avro:name>` or `<SkinName>`, and only when that is
  empty does the stem stand in. The two differ in practice and the difference is real, not noise:
  measured, `Avro Flat (cyan).avroskin` says `Avro Flat`, and `Avro Vista 2.avroskin` says
  `Avro Vista` (its `SkinVersion` is `2.0`). Display names are therefore **not unique** — two
  entries can share one — so a picker keyed on the name alone would silently lose a skin.
- Rows are keyed by `(id, format)`. The name is a label.
- The one deliberate merge: when two entries have the **same display name and different formats**,
  the picker shows **one row with both badges**, prefers the vector file, and falls back to the
  other on failure with a visible notice. Two entries with the same name and the *same* format
  (`Avro Vista` 1.0 and 2.0) are **not** merged: they are different skins with different art.
- Nothing renames, moves, converts or rewrites a skin file. Selecting a skin only records a string.

### 7.2 Where skins are found

In this order:

1. `%APPDATA%\Avro\skins` — the user's directory, created on demand;
2. `%PROGRAMDATA%\Avro Keyboard\Skin` — the legacy install directory, read only;
3. the skin embedded in the binary (`assets/skins/Default.avroskin`, `include_bytes!`).

`scan(dir)` lists regular files only: subdirectories and non-`.avroskin` files are skipped, and a
clean directory produces no output and no notice. Order is deterministic (by id, then format) so a
picker cannot shuffle between runs.

Precedence, across directories: an `(id, format)` pair found earlier shadows the same pair found
later — the user's copy of `Default` wins over the installed one. Entries that differ in format
coexist; that is the pair of §7.1, not a conflict.

### 7.3 No format ever overwrites the other

- An install or export path never writes one format over the other. Writing `Default.avroskin`
  refuses when the existing file at that path parses as the other format, even with `--force`: the
  formats are not translations of each other, and a byte-for-byte overwrite destroys art the user
  cannot regenerate.
- `pack` and `trace` (§8) never read a file and write it back in the other format.
- `skin diff` never writes to either input; its output directory is separate.

### 7.4 A failure is visible, never silent

Every message in §3.6 and §6.5 is user-facing text, and the bar shows it: for v1, one line on
stderr and a disabled menu row reading `Skin failed to load: <reason>`. A rejected skin still leaves
a working bar — the built-in skin is embedded and cannot fail, so "the skin is broken" and "the bar
is broken" are never the same sentence.

### 7.5 The fallback chain

```
chosen skin (as stored) --load failure--> notice::load_failed(id, reason), then the built-in default
                        --success-------> draw it
nothing chosen          ----------------> the built-in default, silently
```

- The built-in skin is embedded in the binary and cannot fail, so a bar is never blank and a
  missing skin directory is not an error.
- A chosen skin that fails to load draws the built-in default **and** reports why (§7.4). A
  fallback the user did not ask for is a fact the bar shows.
- Before giving up, the same skin in its other format is tried once. There are two ways to be the
  same skin: the other file with the chosen **id**, or — for the picker's merged row (§7.1) — the
  single entry whose **display name** matches. `topbar.skin_preference` orders the candidates that
  share one id (`auto` and `vector` try the vector file first, `classic` tries the classic file
  first). Drawing a fallback still produces the notice.
- The display-name branch fires only when that name fits **exactly one** entry in the other format.
  Two files sharing a name and a format are two different skins (`Avro Vista` 1.0 and 2.0), and
  choosing between them is the picker's decision, not the fallback chain's.
- An id is matched **exactly**: no case folding, and no similarity. A failing `Default.avroskin` does
  not become `Default (Classic).avroskin`. The one same-name merge is the picker's display decision
  (§7.1), and it is opt-in.
- A chosen id that names no file falls back to the built-in with a notice naming it: a stale
  `settings.json` must cost the skin, never the bar.
- The preference **orders** formats, it never forbids one: with `classic` set, a vector-only skin
  still draws. Refusing it would turn a preference into a wall.

---

## 8. Authoring workflow

Four commands, in `avro-cli`, documented in its `USAGE` text:

```
avro-cli skin pack   <design-dir> -o <file.avroskin>
avro-cli skin check  <file.avroskin>...
avro-cli skin diff   <a.avroskin> <b.avroskin> [--scale 1|2] [--out <dir>]
avro-cli skin trace  <legacy.avroskin> -o <file.avroskin>
```

### 8.1 `pack`

Input is a directory with `skin.toml` and one SVG per asset:

```
design/Default/
  skin.toml
  bar.svg  logo.svg  logo-over.svg  logo-down.svg  mode-plate.svg …
```

```toml
name = "Default"
designer = "OmicronLab"
comment = "Based on the WMP 11 interface"
bar = { width = 285, height = 30 }

[buttons.avro-icon]
x = 3
y = 0
w = 30
h = 30
normal = "logo.svg"
over   = "logo-over.svg"
down   = "logo-down.svg"

[buttons.keyboard-mode]
x = 35
y = 0
w = 55
h = 22
normal = "mode-plate.svg"      # the plate carries no text
over   = "mode-plate-over.svg"
down   = "mode-plate-down.svg"
label = { align = "center", valign = "middle", family = "Nirmala UI",
          size = 11.5, weight = 700, color = "#f4f8ff" }

[buttons.keyboard-mode.glyphs]
"English" = "mode-english.svg"
"বাংলা"   = "mode-bangla.svg"
```

- `pack` renders each source SVG into a cell of one canvas, records the rects, writes the manifest
  into `<metadata>` and optionally a `<avro:preview>`.
- Each `glyphs` entry becomes an `<avro:glyphs text="…" rect="…">`, with the string kept verbatim
  (UTF-8, no normalisation) so the runtime match is exact.
- A source SVG's intrinsic size must equal the declared `w`×`h`, or be an integer multiple of it.
  Anything else would be scaled on the way in, and the packer refuses to blur artwork.
- **Output is deterministic**: stable packing order, stable coordinates, stable attribute order.
  Packing the same inputs twice produces byte-identical files (`skin pack` twice, compare bytes).
- Refuse to overwrite an existing file unless `--force`, and never write over a file of the other
  format (§7.3).
- The result opens in a browser and in Inkscape with the right colours: it is a real SVG.
- `pack` authors the **layered** form of §3.5 (plates + glyphs). Whole-tile `<avro:state>` entries
  are authored by `trace`, not by `pack`; a hand-written tile form has to be added by hand or
  produced by the tracer.

### 8.2 `check`

Parse, validate against §3.6 and §5, render every declared asset at 1×, print one row per asset
(`asset | rect | size | ok/why`). Exit code 0 when everything renders, 2 on any error. This is the
gate a skin author runs, and the reason §3.6 exists as a table: every row is a message.

### 8.3 `diff`

Render both skins at `--scale` (default 1) and, per asset, report the **max channel delta**, the
**mean absolute delta** and the diff bounding box; with `--out`, write a side-by-side plus a diff
PNG (`tiny-skia`'s `png-format` feature, no new PNG crate). Assets are matched by id and state, not
by rect, so a skin that moved a button still compares its pixels. This is the tool that makes
"pixel-perfect" measurable, and the acceptance test is a `diff` of two files.

### 8.4 `trace`

Convert a legacy v5 skin into a complete vector `.avroskin` — not a design directory: the tracer
already knows every rect, so a round-trip through `pack` could only lose a pixel. It is how the
existing skins become vector **without changing a single pixel at 1×**:

- every run of identical pixels becomes one subpath; nothing is guessed or redrawn;
- runs are grouped by **exact ARGB colour**, one `<path>` per colour (`fill` + `fill-opacity`), one
  `M … h … v … h … Z` subpath per run. Not one `<rect>` per run: a 285×30 gradient bar is ~8,500
  runs and 35k elements, which no parser wants. A bar has a few hundred colours, so the file stays
  in the low hundreds of KB;
- geometry and manifest come straight from the legacy nodes;
- state coverage is exactly what the legacy file had;
- the mode button becomes **six `<avro:state>` tiles** (`{English,বাংলা} × {normal,over,down}`).
  A legacy mode tile is an opaque composite; splitting it into plate + glyphs is a guess and would
  not diff to zero;
- `avro-icon` gets an explicit `hit="0,0,<keyboard-mode.x + 1>,<bar height>"` — the original's
  36 px gutter, which the legacy format has no field for;
- `TopBarMain` becomes `<avro:background>`, `Preview` becomes `<avro:preview>`.

**Trade-off, stated plainly:** a traced skin is bit-exact at 1× and scales cleanly (rectangles are
vector), but it is not artist-friendly — it is a picture of a picture, with thousands of paths and
no layers an author wants to edit. Hand-authored skins are the direction of travel; the traced
default exists so that "vector" is true from day one without a single pixel changing.

**Size is not the point, and it is not predictable.** Measured on the twelve shipped skins, the
traced file is between **0.4× and 4.8×** the BMP: the four `Avro Flat` skins *shrink* (212 KB →
78 KB — large areas of one colour merge into a few runs), while the gradient-heavy ones grow
fourfold (`Avro Vista` 127 KB → 608 KB). In subpaths, an `Avro Flat` skin traces to **3,079
subpaths at ~22 bytes each** (that is the 78 KB); the default to a few thousand more. Tracing buys
exactness at 1× and clean scaling; anyone expecting a uniform size win is expecting the wrong thing.

**Cost, in release.** Warm runs on the default skin: `trace` **50 ms**, `check` **256 ms**, `diff`
**249 ms** (measured by the maintainer; this machine reproduces 50/300/305 ms, the difference being
cold cache and process start). A debug build is three to five times slower and must not be quoted:
Phase 7's startup budget is a fraction of that, and "1.5 s per check" reads as a problem that is not
there.

**The sheet holds 32 pictures, not 31.** A legacy file carries 30 states, `TopBarMain` and
`<Preview>`; the preview is a full-bar picture, so it is a row of the sheet like anything else. It
costs one bar-height of runs — an `Avro Flat` traced file grows 78.7 → **97.9 KB**, the default
526 → **617 KB**, the largest (`Avro Vista 2`) **826,666 bytes** — well under the 1.5 MB stop line.
Anyone counting the sheet's rows should count 32.

### 8.5 `golden` — the fingerprints a change must not move

```
avro-cli skin golden <file.avroskin> --write <file> | --check <file> [--scale 1|2]
```

One line per picture, in the sheet's canonical order:
`id<TAB>state<TAB>label<TAB>w<TAB>h<TAB>scale<TAB>fingerprint`. Thirty-two lines for the
default skin — the preview is the 32nd — and `--check` exits 2 on any difference, naming the line.

The committed pair is `crates/avro-ui/tests/fixtures/skins/default.avroskin` and `default.golden`,
and `cargo test -p avro-ui --features skin` compares them with no display. The golden is generated
from the traced file's render, which `skin diff` proved byte-for-byte equal to the legacy decode, so
the in-repo fixture and the outside-repo oracle agree by construction. A rasteriser version change
fails the same test twice: once through the fingerprints and once through a runtime check of
`Cargo.lock`, whose message says to regenerate deliberately.

**Measured at 2×:** every picture is exactly `2w × 2h`; the traced default's 2× render *is* its 1×
pixels doubled (integer rectangles, as §8.4 promises); a box reduction back to 1× returns the 1×
bytes exactly, so the pinned tolerance is **0**. A curved fixture is used to prove the opposite
property — that a rasterised 2× differs from an upscale — because the traced default cannot.
**Gate:** `avro-cli skin trace` of the parity oracle produces a skin whose `avro-cli skin diff`
against the original is all zeros at 1×.

---

## 9. Known gaps (not this format's problem, recorded so nobody "fixes" them here)

- The bar draws two mode strings, `English` and `বাংলা`. The original draws a third, `ANSI`, when
  Bangla and ANSI output are both on, and `docs/DECISIONS.md` R-D46 describes it as if the code did.
  The format is string-agnostic (`<avro:state label>`, `<avro:glyphs text>`, and the live-text path
  all take any string), so the three-way label is a separate behaviour change with its own test.
- `themes.slint` and `icons.slint` still hold an approximation of the eleven skins. They are data on
  disk, deliberately not compiled (R-D46), and are not this format.
- `SKIN_NAMES` in `topbar_state.rs` lists display strings that no `.avroskin` file carries
  (`Avro Flat (Cyan)` vs the file's `Avro Flat`; `Avro Vista 2` is a file stem whose display name is
  `Avro Vista`). Identity is the file stem (§7.1); that table is a menu order, not a file index.

---

## 10. Conformance checklist

A reader/renderer conforms when all of these hold:

- [ ] `sniff` classifies by content, and refuses v4 before the v5 reader sees it.
- [ ] The vector reader never reads `AvroKeyboardVersion`, and rejects a DTD.
- [ ] All nine ids are required, exactly once, and `keyboard-mode` is the only `avro:mode`.
- [ ] Every asset rect equals its element's `w`×`h` and lies inside the canvas.
- [ ] Mode resolution follows §3.5's order, and a state tile beats plate + glyphs beats plate +
      live text beats the plate alone.
- [ ] `hit` defaults to the draw rect and, when present, is used for hit-testing only.
- [ ] The renderer treats tiles as opaque **or** transparent, never assuming either.
- [ ] Rasterisation follows §4, and the golden test fails on a rasteriser version change.
- [ ] Legacy loading handles 8/16/24/32 bpp, the palette's reserved byte, the all-zero alpha plane,
      top-down and bottom-up, and refuses unknown compression modes by name.
- [ ] Legacy art scales nearest-neighbour, never bilinear, and has no live text.
- [ ] `Added` = 0 removes both the drawing and the hit test.
- [ ] No path writes one format over the other.

---

## 11. Choices this spec makes where the brief is silent (for R-D47)

Recorded here first so the implementation and the decision log agree. Each is a real fork, not a
style preference.

1. **A DTD is refused** (§2). SVG allows it; a skin does not need it, and accepting one means
   accepting entity-expansion and external-subset surface. The packer never writes one.
2. **Sniffing is byte-level** (§2): the BOM/comment/PI skip does not decode the file, so a skin with
   one broken byte still classifies as "not a skin" instead of raising an encoding error first.
3. **The `viewBox` must be `0 0 width height`** (§3.1). Any other value is a scale factor, and the
   whole determinism contract is written against a 1:1 canvas.
4. **Every asset rect equals its element's `w`×`h`** (§3.2). It costs the author nothing (the packer
   enforces it by construction) and buys a renderer with no alignment arithmetic and a per-asset
   byte comparison that means what it says.
5. **Duplicate `(state, label)`, `(state, plate)` and `text` are errors** (§3.5). Otherwise the
   winner depends on document order, which is the one thing a manifest must not depend on.
6. **`hit` must lie inside the bar** (§3.4) — it may exceed the draw rect (the 36 px gutter) but a
   hit area off the bar is a click the window can never receive.
7. **The `avro:label` grammar is closed** (§3.5): three `align` values, three `valign` values, an
   integer weight, `#rrggbb`. SVG's paint syntax is wider, but a fallback label is 55×22 of text and
   anything wider is a second, unreviewed rendering path.
8. **Directory precedence** (§7.2): for the same `(id, format)`, the earlier directory wins, so the
   user's copy of a skin shadows the installed one; different formats never shadow each other.
9. **Rows are keyed by `(id, format)`, not by display name** (§7.1), because display names are not
   unique in the shipped set (`Avro Vista` 1.0 and 2.0). The name+format merge is the only
   exception, and it is opt-in.
10. **`pack` authors the layered mode form only** (§8.1). Whole-tile `<avro:state>` entries come from
    `trace`; a `skin.toml` spelling for them is not in Phase 5's contract, and inventing one before
    the tracer settles the rect layout would be a second schema to keep in sync.
11. **The parity oracle is `Default (Classic).avroskin`**, 139293 bytes, and it exists twice on disk,
    byte-identical (`SHA-256 ABC4AFD9…34E21E`) — `%PROGRAMDATA%\Avro Keyboard\Skin\` and
    `Avro-Dev\assets\skins\` (the second also inside `skins.zip`). The brief's
    `assets\skins\Default.avroskin` does not exist under that name.
12. **`skin_preference` orders, never forbids** (§7.5). The brief says `auto` prefers vector but not
    what `vector` and `classic` do; the reading here is "the format to try first", so setting
    `classic` cannot make a vector-only skin unusable. Matching the setting ignores ASCII case and
    anything unknown is `auto`, because the file is also edited by hand.
13. **The merged row is reconstructed from the display name** (§7.5). `settings.json` stores one id,
    not a pair of files, so after the chosen id's files fail the chain looks for exactly one entry
    with the same display name in the other format, and refuses when the name fits more than one.
    The alternative — storing both ids — would put picker state in the shell's settings file and make
    "which file did I actually get?" depend on a field nobody looks at.
14. **The layered mode picture is composed by the bar, not the rasteriser** (§3.5). A render request
    resolves exactly one rectangle: the state tile, else the rest tile, else the state plate, else
    the rest plate. Plate + glyph art and plate + live text are two rectangles, drawn in order by the
    bar. Compositing inside the renderer would put UI layering — and then text shaping — into the
    part of the code that has to stay pixel-predictable.
15. **The security pass belongs to the manifest pass** (§5), not to `usvg`. See the bullet in §5:
    `usvg` skips what a skin must refuse, so "it rendered" cannot be the proof.
16. **Version 1 has no raster content at all** (§5). Not even a `data:` URI: `raster-images` is off,
    so `usvg` would skip an inlined PNG and log to nobody, and an inlined *SVG* image would still
    render through a path that allocates a full output-size pixmap. One refusal for every `<image>`
    is the only rule that can be checked.
17. **The artwork vocabulary is a whitelist, not a blacklist** (§5). `usvg` 0.47 links `simplecss`
    unconditionally, so `<style>` is applied and can override presentation attributes while a
    blacklist-style pass reports success; and a href check that only looked at `<image>` would never
    see `<feImage href>` inside a filter. The allowed list is `svg g defs path rect circle ellipse
    line polyline polygon linearGradient radialGradient stop use clipPath mask title desc metadata`
    — everything `trace` emits, plus the containers a hand-authored bar needs.
18. **Determinism includes a nesting and a pixel budget** (§4, §5). `usvg` builds its tree by
    recursion, so 50 000 nested `<g>` is a stack overflow rather than a slow render
    (`max_depth`, 64); and a 4096×4096 asset at scale 4 would be a 604 MiB allocation, so
    `w × h × scale² ≤ max_pixels` (4096×4096) is checked **before** the allocator sees it.
19. **`topbar.slint` hard-codes the default skin's geometry, and Phase 7 must stop it.** Lines
    203-204, 256-257 and 263-264 write `285`/`30` as the window and backdrop size, while the shipped
    bars measure 248×28 (`Avro Classic`, `iAvro`) through 339×29 (`Avro Vista`). Every shipped skin
    now loads with its own bar size and its own per-control rects (§6.4), so the Slint layout has to
    take those numbers from the skin model instead of the literals. Recorded here rather than
    discovered in Phase 7.
20. **A bitmap tile is composited, not colour-keyed** (§6.4). The legacy `Normal` tile already
    carries the bar behind its icon, and `Over`/`Down` carry a plate; every tile is opaque. Phase 7
    paints the backdrop and then each tile at its rect, with no transparency or key colour involved —
    one more reason `check` refuses a translucent pixel instead of tolerating one.
21. **`trace` is a compatibility bridge, not a size win** (§8.4). Traced files are three to six
    times the BMP, because they are artwork rather than indexed bitmaps. The value is exactness at
    1× and clean scaling; anyone expecting a smaller file is expecting the wrong thing.

