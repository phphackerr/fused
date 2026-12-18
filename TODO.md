# To do

Work that was postponed or left out on purpose. Remove an item when it lands. Larger goals are in the [roadmap](ARCHITECTURE.md#development-roadmap).

## Elements

- [ ] `<textarea>`: several lines, vertical caret movement, scrolling
- [ ] SVG images: `<img src="icon.svg" />`
- [ ] Images with a path known at run time: `<img src={path} />`, for avatars and galleries
- [ ] Password input
- [ ] Radio buttons and a drop-down list
- [ ] Attribute selectors such as `input[type=checkbox]`. Today a class is needed to style a checkbox and a text input differently.
- [ ] Text in buttons that depends on state: `<button>{label}</button>`
- [ ] `opacity` outside `:disabled`

## Components

- [ ] Default values for props
- [ ] Named slots

## Developer tools

- [ ] Update CSS and static text in a running window, without a restart that loses state
- [ ] VS Code extension: highlighting and errors in `.fused` files
- [ ] Language server
- [ ] Check a full build of a project made by `fused new` without `--path`

## Accessibility

- [ ] Screen readers through AccessKit. `alt` is stored on images but nothing reads it yet.

## Release

- [ ] Application icon and installers
- [ ] Publish usable crates instead of the 0.0.1 placeholders, then shorten the install command to `cargo install fused-cli`
