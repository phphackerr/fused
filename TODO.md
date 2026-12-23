# To do

Work that was postponed or left out on purpose. Remove an item when it lands. Larger goals are in the [roadmap](ARCHITECTURE.md#development-roadmap).

## Elements

- [ ] Keep scrolling a text area while the mouse is held still outside it during a selection
- [ ] `resize` and a height that grows with the text for `<textarea>`
- [ ] Shape only the edited paragraph. A text area lays out all of its text on every edit, which will be slow for very long documents.
- [ ] Font family, weight, line height, and alignment in text inputs
- [ ] SVG images: `<img src="icon.svg" />`
- [ ] Images with a path known at run time: `<img src={path} />`, for avatars and galleries
- [ ] Password input
- [ ] System dialogs for opening and saving files. `FolderDialog` chooses folders only.
- [ ] `<option>` elements and typing a letter to jump to an option in a list
- [ ] Attribute selectors such as `input[type=checkbox]`. Today a class is needed to style a checkbox and a text input differently.
- [ ] `transform: rotate()`, shadows, and transitions of sizes
- [ ] Subpixel (ClearType) text in disabled elements. A group with opacity is drawn with gray smoothing.

## Components

- [ ] Default values for props
- [ ] Named slots
- [ ] Pass `font-size` into child components, as `color` is

## Developer tools

- [ ] Update CSS and static text in a running window, without a restart that loses state
- [ ] VS Code extension: highlighting and errors in `.fused` files
- [ ] Language server
- [ ] Check a full build of a project made by `fused new` without `--path`
- [ ] Draw pictures in CI again. The software driver on `windows-latest` crashes with an access violation, so `WGPU_BACKEND` turns those tests off there.

## Editor and terminal

These live in the `fused-editor` and `fused-terminal` repositories.

- [ ] Convert line endings in multi-line completions and other language server edits to those of the document
- [ ] Try mouse reporting in a real full-screen program

## Accessibility

- [ ] Screen readers through AccessKit. `alt` is stored on images but nothing reads it yet.

## Release

- [ ] Installers, and an icon for the executable. The window has one through `WindowOptions`.
- [ ] Publish usable crates instead of the 0.0.1 placeholders, then shorten the install command to `cargo install fused-cli`
