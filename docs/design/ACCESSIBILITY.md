# Blur — Accessibility

The Focus Canvas is designed so the app is fully operable without a mouse and
readable under the bundled Furusato palette.

## Keyboard-only operation

Every view and action is reachable from the keyboard:

- The command palette (`Ctrl+Shift+P`, or `Alt+X`) is the single hub for
  navigation, opening files, and running actions.
- The navigator toggles with `Ctrl+B`; within it, the tree is operable by
  keyboard (expand/collapse folders, open files).
- `Esc` closes overlays and returns focus to the window.
- The editor accepts all standard editing and navigation keys.

No control requires a pointer: the title-bar toggles, tab strip, and action bar
buttons are all reachable via the palette and keyboard navigation.

## Focus management

- The shell root tracks a focus handle; key dispatch flows root → focused
  element.
- Opening an overlay moves focus into it; closing (`Esc` or backdrop click)
  returns focus to the window and restores the prior context.
- Interactive controls are focusable stateful elements with stable `ElementId`s
  so focus is preserved across re-renders.

## Color and contrast

The Furusato palette was chosen for legibility on a dark ground:

- Primary text (`#adbac7`) on the canvas (`#090b0d`) and on panels
  (`#07080a`) sits well above WCAG AA.
- Secondary/muted text (`#8a949e`) is reserved for chrome and meta; it is not
  used for essential information.
- Semantic colors are paired with position and iconography, not color alone:
  git status is also worded ("clean" / "N mod"); diff additions/deletions use
  distinct backgrounds and are not distinguished by hue only.
- The accent (`#64778d`) is used for active states and is never the sole
  carrier of meaning.

## Semantic structure

- The shell is a single column (title bar → workspace → status bar), which
  maps cleanly to a screen reader's linear traversal.
- Section headers (`section_label`) mark panel regions.
- Lists (tree, palette, view rows) use list-row semantics with an active state
  so the current selection is announced.

## Density and scale

- Spacing and control heights scale with the theme (`theme.scaled(...)`),
  supporting the Settings → Typography density preferences without breaking
  layout.
- Touch targets for the navigator toggles and action bar use compact but
  consistent hit areas.

## Reduced motion

Motion is functional only (hover, focus, collapse). There is no decorative
animation, so there is nothing that must be suppressed for users who prefer
reduced motion; transitions are short and non-essential.
