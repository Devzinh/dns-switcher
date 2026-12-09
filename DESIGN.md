# Design

DNS Switcher is a small Windows utility people open, glance at, and close. The interface should feel like part of the system: quiet surfaces, one action that stands out, and color only where a number needs attention.

The tokens live in [`src/theme.rs`](src/theme.rs). This file explains them; change both together.

## Principles

1. **Color means something.** Normal values are neutral gray. Amber means slow, red means packets are being lost. Green marks only the primary action, the selection and the recommended server.
2. **One primary button per screen.** **Apply DNS** is the only filled, colored button. **Find fastest** is secondary (neutral fill). Everything else is text-only.
3. **Space, not lines.** Groups are separated by spacing and a slightly lighter surface. No boxes inside boxes, no zebra stripes, no row dividers. The table keeps a single rule under its header.
4. **Nothing pure.** No `#000000`, no `#FFFFFF`. Surfaces are a cool slate, and text never reaches full white.
5. **Numbers line up.** IP addresses and times use JetBrains Mono (tabular figures) and are right-aligned in their columns.
6. **No decoration.** No shadows, glows, gradients, icons inside buttons or all-caps labels. The window title bar already names the app, so the content doesn't repeat it.

## Color

| Token | Hex | Use |
|---|---|---|
| `SURFACE` | `#16191E` | Window background |
| `SURFACE_RAISED` | `#1C2026` | Table, server list, segmented controls |
| `SURFACE_HOVER` | `#232830` | Hovered row, secondary button |
| `SURFACE_SELECTED` | `#262D36` | Selected row and segment |
| `LINE` | `#2B313A` | The table header rule, input outlines |
| `TEXT` | `#E3E6EA` | Names, primary values |
| `TEXT_SECONDARY` | `#9AA3AE` | Normal metrics, IP addresses, labels |
| `TEXT_TERTIARY` | `#68717D` | Column headers, placeholders, "unknown" |
| `ACCENT` | `#267547` | Primary button fill, toggle on |
| `ACCENT_HOVER` | `#22693F` | Primary button under the pointer (darker, so its text keeps contrast) |
| `ACCENT_PRESSED` | `#1D5A36` | Primary button while pressed |
| `ACCENT_TEXT` | `#6CC08D` | Radio mark, "Fastest" label, success check |
| `ON_ACCENT` | `#F2F5F3` | Text on the primary button |
| `WARN` | `#C9A15A` | Slow values (median and p95 ≥ 100 ms, cold ≥ 150 ms, CDN ≥ 80 ms), loss ≥ 10% |
| `DANGER` | `#D9786F` | Loss ≥ 20%, errors |

Contrast on `SURFACE_RAISED` (WCAG): `TEXT` 13.1:1, `TEXT_SECONDARY` 6.4:1, `ACCENT_TEXT` 7.4:1, `WARN` 6.8:1, `DANGER` 5.3:1, `TEXT_TERTIARY` 3.3:1 (column headers and hints only). `ON_ACCENT` on `ACCENT`: 5.1:1.

## Type

| Role | Font | Size |
|---|---|---|
| Body, buttons | Inter Regular | 13.5 |
| Names, selected segment | Inter SemiBold | 13.5 |
| Secondary text, status line | Inter Regular | 12.5 |
| Column headers | Inter Regular | 12, `TEXT_TERTIARY` |
| IPs, times | JetBrains Mono | 12.5 |
| IPs in the table | JetBrains Mono | 12 |
| Simple-mode lookup time | JetBrains Mono | 15 |

Sentence case everywhere, including column headers and status labels.

## Spacing and shape

Spacing comes from a 4 px scale: `4, 8, 12, 16, 20, 24, 32`.

| Token | Value | Use |
|---|---|---|
| `SPACE_PAGE` | 20 | Window side margins |
| `ROW_HEIGHT` | 40 | Table rows |
| `CARD_HEIGHT` | 56 | Simple-mode server rows |
| `CONTROL_HEIGHT` | 32 | Inputs, segmented controls |
| `BUTTON_HEIGHT` | 36 | Footer buttons |
| `RADIUS` | 8 | Containers |
| `RADIUS_SMALL` | 6 | Controls, rows |

## Motion

Motion answers the user and never decorates.

| Token | Value | Use |
|---|---|---|
| `MOTION_FAST` | 120 ms | Hover fill and text color on buttons, rows, cards and segments |
| `MOTION` | 200 ms | Selection (radio dot grows, row fill), the sliding segment, results fading in, status text, mode change |
| `MOTION_REVEAL` | 1.4 s | One-time highlight on the fastest server after a test |

- Every curve is ease-out (cubic): fast start, soft landing.
- Buttons: tertiary actions are text at rest and gain a `SURFACE_HOVER` fill under the pointer, sized to the same 36 px box as the primary button, so the hover shows exactly what is clickable. Pressed states darken; keyboard focus draws a 1.5 px `ACCENT_TEXT` ring. Disabled controls drop to 40% opacity.
- While a test runs, waiting cells breathe between 25% and 85% opacity on a 1.6 s cycle.
- The fastest server gets the only "moment": its row tints with `ACCENT_TEXT` at 10% and one ring expands from its radio mark, both fading out. No particles, confetti or loops.
- When Windows has animations turned off (Settings, Accessibility, Visual effects), every duration becomes one frame and nothing pulses.

## Layout

```
┌─ window title bar: DNS Switcher ────────────────────────────────┐
│ [Ethernet ▾] ⟳   ● Automatic 192.168.1.1          [Simple|Adv.] │  header, no rule below
│                                                                 │
│  Default 27 | Secure 10 | Family 10    ○ IPv6     + Custom DNS  │  advanced only
│ ┌─────────────────────────────────────────────────────────────┐ │
│ │ Server        Addresses        Median  p95 … Cold  CDN  Loc │ │  one rule under header
│ │ ○ Cloudflare  1.1.1.1 / …       7 ms  10 ms   61 ms 7 ms SP │ │  40 px rows, hover only
│ │ ◉ Quad9       9.9.9.9 / …       2 ms   5 ms   57 ms 1 ms RJ │ │  selected: lighter surface
│ └─────────────────────────────────────────────────────────────┘ │
│ ✓ DNS changed to 9.9.9.9 on "Ethernet".                         │  status line, part of footer
│ [Apply DNS] [Find fastest]              Flush cache  Restore    │
└─────────────────────────────────────────────────────────────────┘
```

Everything is left-aligned except numbers, which are right-aligned in their columns. "In use" and "Fastest" are short words next to the server name, not filled badges.
