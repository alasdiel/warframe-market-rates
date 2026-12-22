---
name: Warframe Market Trends
description: Precision trading ledger for Warframe spread flips, Prime set arbitrage, and polite on-demand market scanning.
colors:
  ground-obsidian: "#07080b"
  surface-slate: "#0f1117"
  surface-elevated: "#161923"
  border-hairline: "#222633"
  border-strong: "#5f687a"
  ink-primary: "#f6f2e9"
  ink-secondary: "#c1c7d4"
  ink-muted: "#98a0b0"
  accent-orokin: "#f2c15a"
  accent-orokin-hover: "#f7d07c"
  accent-ink: "#0c0a05"
  accent-tint: "#1c1910"
  profit-emerald: "#58e1e8"
  profit-tint: "rgba(88, 225, 232, 0.08)"
  warning-amber: "#f2c15a"
  warning-tint: "rgba(242, 193, 90, 0.10)"
  loss-coral: "#f27d7a"
  loss-tint: "rgba(242, 125, 122, 0.08)"
typography:
  title:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "22px"
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: "-0.015em"
  heading:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "20px"
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: "-0.01em"
  subheading:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: 1.3
    letterSpacing: "0em"
  body:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
    letterSpacing: "0em"
  control:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "13px"
    fontWeight: 500
    lineHeight: 1.4
    letterSpacing: "0em"
  label:
    fontFamily: "\"Segoe UI\", system-ui, -apple-system, BlinkMacSystemFont, \"Noto Sans\", sans-serif"
    fontSize: "12px"
    fontWeight: 600
    lineHeight: 1.35
    letterSpacing: "0.02em"
  mono:
    fontFamily: "\"SFMono-Regular\", ui-monospace, \"Cascadia Mono\", Consolas, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
    letterSpacing: "0em"
rounded:
  sm: "4px"
  md: "6px"
  lg: "8px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.accent-orokin}"
    textColor: "{colors.accent-ink}"
    rounded: "{rounded.md}"
    padding: "8px 12px"
  button-primary-hover:
    backgroundColor: "{colors.accent-orokin-hover}"
  button-secondary:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.ink-primary}"
    borderColor: "{colors.border-strong}"
    rounded: "{rounded.md}"
    padding: "8px 12px"
  input-field:
    backgroundColor: "{colors.ground-obsidian}"
    textColor: "{colors.ink-primary}"
    borderColor: "{colors.border-strong}"
    rounded: "{rounded.md}"
    padding: "8px 12px"
  status-badge:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.ink-secondary}"
    rounded: "{rounded.sm}"
    padding: "4px 10px"
  toast-notification:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.ink-primary}"
    borderColor: "{colors.border-strong}"
    rounded: "{rounded.md}"
    padding: "8px 12px"
  workspace-panel:
    backgroundColor: "{colors.surface-slate}"
    textColor: "{colors.ink-primary}"
    rounded: "{rounded.lg}"
    padding: "16px"
---

# Design System: Warframe Market Trends

## Overview
**Creative North Star: "The Orokin Ledger"**
Designed in **Operate** mode for a player running the dashboard on a second monitor alongside Warframe in a low-light room. The interface borrows the disciplined warmth of burnished brass and charcoal slate rather than generic neon-cyan dark mode: calm obsidian grounds, single-hairline structural separation, and crisp tabular numerals let profit spreads, executable ROI, and order depth read in a single glance.

Every layout choice favors scanability, stability, and zero surprise. The workspace is organized into 5 core trading & operations tabs (**Spread Flips**, **Prime Set Arbitrage**, **Valuations**, **Trade Log**, and **Scanner & Watchlist**) plus a dedicated 6th **Catalysts** tab (**Catalysts & Rotation Clocks**). Controls stay consistent across every view, feedback routes through a fixed bottom-right toast queue, and clicking or activating any item opens a co-located side Inspector rather than interrupting workflow with a modal dialog.

**Key Characteristics:**
- Warm charcoal-obsidian ground (`#101215`) paired with neutral slate panels (`#171a1f`), elevated interactive surfaces (`#20242b`), and a single burnished Orokin gold action accent (`#e2a84b`).
- Strictly flat elevation via `1px` hairline structural dividers (`#2b303a`), `>= 3.0:1` interactive borders (`#68707e`), and surface value shifts — zero nested bordered cards, zero glowing halos, zero decorative gradients.
- Full `tabular-nums` alignment across every platinum price, ROI percentage, order depth, and 48h volume cell.
- Consistent stroke-based inline SVG icons and a geometric Orokin prism brand mark in place of status dots or emoji glyphs.

## Colors
Restrained dark-room ledger palette: warm charcoal surfaces carry all layout structure, Orokin brass signals primary actions and selected states, and muted emerald/amber/coral appear strictly where profit, outlier risk, or API error meaning requires them.

### Primary
- **Orokin Gold** (`#e2a84b`): Primary action buttons, active tab underline, selected table row marker, and 90d/48h median price line.
- **Orokin Hover** (`#ebb866`): Hover fill for primary buttons.
- **Orokin Ink** (`#14110b`): High-contrast dark ink on Orokin Gold buttons.
- **Orokin Tint** (`#2b2418`): Tinted background for active selections and variant badges.

### Semantic State
- **Profit Emerald** (`#46c484`) on **Profit Tint** (`#172921`): Positive spread profit, positive ROI %, and instant-arbitrage badges.
- **Warning Amber** (`#e7b04f`) on **Warning Tint** (`#2b2316`): Outlier seller warnings (`>30%` gap to second ask), partial scan errors, and truncated batch notices.
- **Loss Coral** (`#ec7a76`) on **Loss Tint** (`#2d1b1b`): Negative instant-arbitrage margins, missing Prime set parts, and `429` rate-limit alerts.

### Neutral
- **Ground Obsidian** (`#101215`): Page canvas and form input wells.
- **Surface Slate** (`#171a1f`): Top navigation bar, table panels, and side Inspector container.
- **Surface Elevated** (`#20242b`): Secondary buttons, hover highlights, and sticky table headers.
- **Border Hairline** (`#2b303a`): Panel boundaries, nav hairlines, and interior row/section dividers.
- **Border Strong** (`#68707e`): Interactive input borders, button outlines, sticky table header dividers, segmented control frames, and toast borders (maintaining `>= 3.0:1` non-text contrast against obsidian `#101215`, slate `#171a1f`, and elevated `#20242b` surfaces).
- **Ink Primary** (`#f0ece4`): Item names, primary numeric figures, and headings.
- **Ink Secondary** (`#b6afa4`): Table column headers, form labels, and secondary values.
- **Ink Muted** (`#928b80`): Timestamps, item slugs, and supporting metadata (maintaining `>= 4.5:1` contrast on slate).

### Named Rules
**The Earned Accent Rule.** Orokin Gold and semantic green/amber/coral appear only on interactive actions, active selection, and real financial/API state — never as ambient glow, decorative stripes, or background washes.

## Typography
**UI & Data Sans:** `"Segoe UI", system-ui, -apple-system, BlinkMacSystemFont, "Noto Sans", sans-serif` — zero external CDN dependency, crisp hinting on Linux/Windows/macOS desktop webviews, and reliable `tabular-nums` alignment.
**Code & Slug Mono:** `"SFMono-Regular", ui-monospace, "Cascadia Mono", Consolas, monospace` — used strictly for raw `url_name` slugs and error stage identifiers.

### Hierarchy
- **Title (`h1`)** (`22px`, `600`, `1.25` line-height, `-0.015em` tracking): Application title in the top utility bar (`1.57x` over body size).
- **Heading (`h2`)** (`20px`, `600`, `1.25` line-height, `-0.01em` tracking): Active workspace view title and Inspector item title (`1.43x` over body size).
- **Subheading (`h3`)** (`16px`, `600`, `1.3` line-height): Inspector sub-sections (Order Book, Price History) and Scanner config sections.
- **Body** (`14px`, `400`, `1.5` line-height): Table cells, filter descriptions, empty-state guidance (`max-width: 65ch` on prose blocks).
- **Control** (`13px`, `500`, `1.4` line-height): Buttons, tabs, inputs, and select triggers.
- **Label** (`12px`, `600`, `1.35` line-height, `0.02em` tracking): Table column headers, badges, and form field captions (strict `>= 12px` legibility floor).

## Layout
- **Top Utility Bar:** Full-width `56px`–`64px` bar holding the geometric SVG emblem + `h1` title on the left, with the Live Stream status pill/toggle, rate-limit/catalog status badge, and `Refresh Catalog` button on the right.
- **Primary Workspace Navigation (6-Tab IA):** Horizontal tab strip switching across **5 core trading & operations tabs** (**Spread Flips**, **Prime Set Arbitrage**, **Valuations**, **Trade Log**, and **Scanner & Watchlist**) plus the dedicated 6th **Catalysts** tab (**Catalysts & Rotation Clocks**). Active tabs use flat styling with a `2px` burnished Orokin Gold bottom underline (`#e2a84b`) sitting flush (`margin-bottom: -1px`) on the nav's `1px` bottom hairline (`#2b303a`), support `ArrowLeft` / `ArrowRight` / `Home` / `End` keyboard navigation, and scroll horizontally on narrow viewports (`<= 720px`).
  - **Spread Flips:** 7-column compact ledger (`Item & Variant`, `Bid / Ask`, `Spread`, `ROI`, `Depth`, `48h Vol`, `Watch`) with 4 primary filters visible (`Filter Name`, `Trader Status`, `Sort By`, `Watchlist only`) plus a collapsible `Filters (N)` secondary drawer and `Reset` action.
  - **Prime Set Arbitrage:** 8-column set-vs-parts breakdown with expandable part rows and compact cell padding when the Inspector is docked.
  - **Valuations:** 4-option segmented calculator control (`Ducats / Plat`, `Ayatan Endo / Plat`, `Relic Refinements`, `Mod Rank Upgrades`) paired with filter-aware empty states and watchlist/pin parity across all 4 tables.
  - **Trade Log:** Realized portfolio summary strip, item catalog autocomplete (`#trade-url-name`) with live profit/ROI preview, and clickable logged rows.
  - **Scanner & Watchlist:** Segmented sub-tabs separating **Market Scanner** (load-only preset pills, primary scan source/filter controls, collapsible `Advanced Scan Settings`, live elapsed scan progress & browser cancel) from **Watchlist & Catalog** (flattened catalog search results and pinned watchlist).
  - **Catalysts:** Dedicated top-level workspace view for tracking recurring events, Baro Ki'Teer rotations, and Prime Resurgence cycles alongside manual occurrence entries.
- **Two-Column Desktop / Stacked Mobile Split:** On desktop (`>= 1080px`), the active trade view occupies the fluid left track (`minmax(0, 1fr)`) and the Inspector docks alongside it (`430px`) when an item is selected. Below `1080px` (including `390x844` mobile), the Inspector stacks above the main view and scrolls into view (respecting `prefers-reduced-motion`), with horizontal scroll containment confined to `.table-scroll` and zero page-level horizontal overflow.
- **Spacing Rhythm:** Tight `8px`–`12px` gaps inside filter toolbars and form groups; generous `16px`–`24px` separation between primary workspace sections, with heading top spacing always exceeding bottom spacing.

## Elevation & Depth
Flat tonal layering only. Hierarchy comes from `#101215` ground -> `#171a1f` panel -> `#20242b` interactive surface separated by `1px solid #2b303a` structural hairlines and `#68707e` interactive borders. No `box-shadow` glows, no hard offset shadows, and no cards nested inside cards. Interior sections such as `.empty-state`, `.catalog-results`, and `.chart-wrap` are flattened directly onto the panel or ground with `1px solid #2b303a` hairline dividers instead of nested bordered boxes.

## Shapes
- **Sharp (`0px`):** Flat underline workspace tabs (`.tab-btn`) and flattened hairline-separated interior sections (`.empty-state`, `.catalog-results`, `.chart-wrap`).
- **Small (`4px`):** Status badges, variant chips, preset pills, and segmented tab buttons.
- **Medium (`6px`):** Buttons, form inputs, select dropdowns, segmented control frames, and toast notifications.
- **Large (`8px`):** Primary workspace containers, Inspector panel, and alert banners.
- All enclosed boxes use uniform full `1px` borders; one-sided accent borders on rounded boxes are prohibited.

## Components
- **Primary Button:** Orokin Gold `#e2a84b` fill, `#14110b` ink, `min-height: 36px`, `8px 12px` padding, `6px` radius. Hover shifts to `#ebb866` with zero dimension change; `:focus-visible` draws a `2px solid #f0ece4` outline with `2px` offset; `:disabled` dims to `0.55` opacity with `not-allowed` cursor.
- **Secondary / Ghost Button:** `#20242b` fill (or transparent for ghost/reset actions), `1px solid #68707e` border (`#2b303a` on ghost), `#f0ece4` ink, `min-height: 36px`, `8px 12px` padding, `6px` radius. Destructive delete actions (presets, logged trades, manual catalysts) use a 2-step inline `.btn-danger-confirm` confirmation (`Confirm?` in `#ec7a76` on `#2d1b1b`) rather than `window.confirm()`.
- **Inputs & Selects:** `#101215` fill, `1px solid #68707e` border, `#f0ece4` ink, `8px 12px` padding, `6px` radius, `min-height: 36px`. Tag selectors across Spreads, Scanner, and Catalog share identical human-readable labels (`All Tags`, `Prime`, `Sets`, `Mods`, `Arcanes`, `Relics`, `Ayatan`).
- **Segmented Controls:** `#101215` track framed with `1px solid #68707e` holding `4px`-radius `.segmented-btn` tabs (`#2b2418` fill, `#e2a84b` ink/border when active) with `ArrowLeft` / `ArrowRight` / `Home` / `End` keyboard navigation for **Valuations** calculators and **Scanner & Watchlist** sub-tabs.
- **Data Tables:** Vertically bounded `.table-scroll` (`max-height: calc(100vh - 280px)`) with sticky `#20242b` headers (`z-index: 2`, `box-shadow: inset 0 -1px 0 #68707e`), `10px 12px` cell padding (`6px 8px` when Inspector is docked), `tabular-nums` right-aligned numeric columns, and non-destructive row selection. Row activation uses native focusable `<button class="item-title-btn">` controls (no `tr[tabindex="0"]` double tab stops) with `aria-current="true"` on the active item, while clicking anywhere on `tr.trade-row` opens the Inspector via mouse delegation.
- **Inspector Drawer:** Non-modal `430px` side panel displaying uniform-height `.inspector-actions` (`Log Trade`, `Pin`, `Refresh Orders`, all `min-height: 36px`), a single-column vertically stacked Order Book (`Buy Bids` above `Sell Asks` inside `max-height: 220px` scrollable tables so `Plat` and `Copy` never clip), a hairline-separated Mod Rank-Upgrade Calculator when applicable, and an inline `<svg>` 90d/48h price & volume chart (`#565e6b` volume bars, `#b6afa4` dashed average, `#e2a84b` solid median line, `#e7b04f` catalyst markers). Dismissible with `Esc` or the close button, restoring focus to the triggering `.item-title-btn` or active panel heading.
- **Toast Notification Queue:** Fixed bottom-right `.toast-region` (`20px` inset desktop, `16px` mobile) stacking up to 4 flat `#20242b` cards with `1px solid #68707e` border (`#172921`/`#46c484` for success, `#2d1b1b`/`#ec7a76` for error) and zero `box-shadow`. Uses `role="alert"` (`aria-live="assertive"`) for errors (persistent until dismissed) and `role="status"` (`aria-live="polite"`) with hover/focus-paused `4500ms` auto-dismiss for normal/success notices.
- **Touch & Motion Accessibility:** Under `@media (pointer: coarse), (max-width: 720px)`, interactive buttons, tabs, segmented controls, inputs, selects, whisper copy buttons, preset pills, and toast dismiss buttons enforce `min-height: 44px` (`44px x 44px` minimum on icon-only/compact action buttons). Under `@media (prefers-reduced-motion: reduce)`, transitions, animations, and smooth scrolling are disabled.

## Do's and Don'ts
### Do:
- **Do** align all platinum prices, spreads, ROI %, depths, and volumes with `font-variant-numeric: tabular-nums`.
- **Do** keep all body text `>= 14px`, all functional labels, headers, and badges `>= 12px`, and interactive non-text borders `>= 3.0:1` contrast (`#68707e`).
- **Do** surface explicit variant badges (`Rank 10`, `Radiant`, `2A / 2C`) and `Outlier` warnings inline with item names.
- **Do** use native `.item-title-btn` buttons with `aria-current="true"` for keyboard row activation, `44px` minimum touch targets on coarse/mobile pointers, and `@media (prefers-reduced-motion: reduce)` fallbacks.
- **Do** provide filter-aware `"Reset Filters"` recovery buttons inside empty states and route transient status/error feedback to the bottom-right toast queue.

### Don't:
- **Don't** nest bordered cards inside other bordered cards; flatten `.empty-state`, `.catalog-results`, and `.chart-wrap` with hairline dividers (`#2b303a`) and whitespace inside panels.
- **Don't** place `tabindex="0"` on `<tr class="trade-row">` when a native focusable `.item-title-btn` already lives in the row (avoid double tab stops).
- **Don't** add kicker/eyebrow labels above headings, numbered section prefixes (`01 / 02`), gradient text, pulsing status dots, or emoji icons.
- **Don't** use `Inter`, `Roboto`, `Space Grotesk`, or cyan/purple-on-dark palettes.
- **Don't** open modal dialogs for inspecting orders or charts or use `window.alert()` / `window.confirm()`; use the inline/side Inspector and 2-step inline delete confirmation.
