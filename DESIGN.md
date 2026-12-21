---
name: Warframe Market Trends
description: Precision trading ledger for Warframe spread flips, Prime set arbitrage, and polite on-demand market scanning.
colors:
  ground-obsidian: "#101215"
  surface-slate: "#171a1f"
  surface-elevated: "#20242b"
  border-hairline: "#2b303a"
  border-strong: "#3c4351"
  ink-primary: "#f0ece4"
  ink-secondary: "#b6afa4"
  ink-muted: "#928b80"
  accent-orokin: "#e2a84b"
  accent-orokin-hover: "#ebb866"
  accent-ink: "#14110b"
  accent-tint: "#2b2418"
  profit-emerald: "#46c484"
  profit-tint: "#172921"
  warning-amber: "#e7b04f"
  warning-tint: "#2b2316"
  loss-coral: "#ec7a76"
  loss-tint: "#2d1b1b"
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
    padding: "8px 14px"
  button-primary-hover:
    backgroundColor: "{colors.accent-orokin-hover}"
  button-secondary:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.ink-primary}"
    rounded: "{rounded.md}"
    padding: "8px 14px"
  input-field:
    backgroundColor: "{colors.ground-obsidian}"
    textColor: "{colors.ink-primary}"
    rounded: "{rounded.md}"
    padding: "8px 12px"
  status-badge:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.ink-secondary}"
    rounded: "{rounded.sm}"
    padding: "4px 10px"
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

Every layout choice favors scanability, stability, and zero surprise. Controls stay consistent across Spread Flips, Prime Set Arbitrage, and Watchlist & Scanner, while clicking any trade opens a co-located side Inspector rather than interrupting workflow with a modal dialog.

**Key Characteristics:**
- Warm charcoal-obsidian ground (`#101215`) paired with neutral slate panels (`#171a1f`) and a single burnished Orokin gold action accent (`#e2a84b`).
- Strictly flat elevation via `1px` borders (`#2b303a`) and surface value shifts — zero nested cards, zero glowing halos, zero decorative gradients.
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
- **Border Hairline** (`#2b303a`): Panel boundaries and row dividers.
- **Border Strong** (`#3c4351`): Interactive input borders and hover outlines.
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
- **Top Utility Bar:** Full-width `56px`–`64px` bar holding the geometric SVG emblem + `h1` title on the left, rate-limit/catalog status badge and `Refresh Catalog` button on the right.
- **Primary Workspace Navigation:** Horizontal tab strip switching cleanly between **Spread Flips**, **Prime Set Arbitrage**, and **Watchlist & Scanner** with keyboard `ArrowLeft` / `ArrowRight` support.
- **Two-Column Desktop / Stacked Mobile Split:** On desktop (`>= 1080px`), the active trade view occupies the fluid left track (`minmax(0, 1fr)`) and the Inspector docks alongside it (`420px`) when an item is selected. Below `1080px` (including `390x844` mobile), the layout stacks cleanly with horizontal scroll containment confined to dense data tables (`.table-scroll`) and zero page-level horizontal overflow.
- **Spacing Rhythm:** Tight `8px`–`12px` gaps inside filter toolbars and form groups; generous `16px`–`24px` separation between primary workspace sections, with heading top spacing always exceeding bottom spacing.

## Elevation & Depth
Flat tonal layering only. Hierarchy comes from `#101215` ground -> `#171a1f` panel -> `#20242b` interactive surface separated by `1px solid #2b303a` borders. No `box-shadow` glows, no hard offset shadows, and no cards nested inside cards.

## Shapes
- **Small (`4px`):** Status badges, variant chips, and inline tag pills.
- **Medium (`6px`):** Buttons, form inputs, select dropdowns, and tab buttons.
- **Large (`8px`):** Primary workspace containers, Inspector panel, and status banners.
- All corners use uniform full borders (`1px solid`); one-sided accent borders on rounded boxes are prohibited.

## Components
- **Primary Button:** Orokin Gold `#e2a84b` fill, `#14110b` ink, `8px 14px` padding, `6px` radius. Hover shifts to `#ebb866` with zero dimension change; `:focus-visible` draws a `2px solid #f0ece4` outline with `2px` offset; `:disabled` dims to `0.55` opacity with `not-allowed` cursor.
- **Secondary / Ghost Button:** `#20242b` fill (or transparent inside table rows), `1px solid #3c4351` border, `#f0ece4` ink, `8px 14px` padding, `6px` radius.
- **Inputs & Selects:** `#101215` fill, `1px solid #3c4351` border, `#f0ece4` ink, `8px 12px` padding, `6px` radius, `min-height: 36px` (expanded to `42px` on coarse touch viewports).
- **Data Tables:** Sticky `#20242b` headers, `10px 12px` cell padding, `tabular-nums` right-aligned numeric columns, hover highlight without layout shift, and keyboard-focusable rows (`Enter` / `Space` opens Inspector).
- **Inspector Drawer:** Non-modal side panel displaying live Buy/Sell order tables (`/api/orders/{url_name}`) and an inline `<svg>` 90d/48h closed price & volume chart (`/api/stats/{url_name}`), dismissible with `Esc` or the close button.

## Do's and Don'ts
### Do:
- **Do** align all platinum prices, spreads, ROI %, depths, and volumes with `font-variant-numeric: tabular-nums`.
- **Do** keep all body text `>= 14px` and all functional labels, headers, and badges `>= 12px`.
- **Do** surface explicit variant badges (`Rank 10`, `Radiant`, `2A / 2C`) and `Outlier` warnings inline with item names.
- **Do** provide actionable recovery buttons inside every empty state and error banner.

### Don't:
- **Don't** nest bordered cards inside other bordered cards; use hairline dividers and whitespace inside panels.
- **Don't** add kicker/eyebrow labels above headings, numbered section prefixes (`01 / 02`), gradient text, pulsing status dots, or emoji icons.
- **Don't** use `Inter`, `Roboto`, `Space Grotesk`, or cyan/purple-on-dark palettes.
- **Don't** open modal dialogs for inspecting orders or charts; use the inline/side Inspector.
