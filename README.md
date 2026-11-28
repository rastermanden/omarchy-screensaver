# omarchy-screensaver

The [Omarchy](https://omarchy.org) screensaver: a native Wayland overlay on every display that animates your branding text with [ttfx](https://github.com/omacom/ttfx) effects. A key press, click, scroll or mouse movement dismisses it.

## In Omarchy

Omarchy installs it as the `omarchy-screensaver` package, at `/usr/lib/omarchy-screensaver/omarchy-screensaver`, and starts it through `omarchy-launch-screensaver`, both when the session goes idle and from _System > Screensaver_. It:

- draws the text in `~/.config/omarchy/branding/screensaver.txt`, falling back to the bundled `assets/screensaver.txt`
- stays off while the `screensaver-off` toggle is set (`omarchy toggle screensaver`), or while the session is locked
- maps one layer surface per display under the namespace `org.omarchy.screensaver`, which is how Omarchy's tools find it
- runs one instance at a time, and on Hyprland hides the cursor while it is up and restores it when it exits
- appears and disappears at once, exiting on input, `SIGTERM`, `SIGINT`, `SIGHUP` or `SIGQUIT`

## Options

```bash
omarchy-launch-screensaver [force] [options]
```

- `force`: start even when the toggle is set or the session is locked
- `--input PATH`: draw this file instead of the branding text
- `--effect NAME`: pin one effect instead of picking at random; the names are ttfx's effects (`ttfx --help`)
- `--include-effects LIST`, `--exclude-effects LIST`: narrow the random pick
- `--seed N`: repeat the same effect and animation
- `--no-theme`: disable Omarchy theme palette loading (same as `OMARCHY_SCREENSAVER_THEME=off`)
- `--background MODE`: `auto` (default), `black`, `theme`, or `#rrggbb`
- `--headless --frames N --cols N --rows N`: render without a display, for tests

`--help` lists the rest.

## Theme

When `~/.local/state/omarchy/current/theme/colors.toml` is present and readable, the screensaver tints ttfx's final gradients (and `synthgrid`'s grid and text gradients) with the active theme's `accent` and `bright_foreground` (checked for WCAG contrast `>= 3.0` against the resolved canvas background, falling back to contrasting palette colours or a background-inverse colour), uses the theme's spectrum keys (`red`, `orange`, `yellow`, `green`, `blue`, `magenta`) for `colorshift`, and sets unstyled text to a contrasting foreground.

- `--background auto` (default) keeps a `#000000` canvas for dark themes and switches to the theme's `background` for light themes. Use `--background theme` to always use the theme background, `--background black` to keep `#000000` with themed foreground colours, or `--background #rrggbb` for an explicit colour.
- `--no-theme` or `OMARCHY_SCREENSAVER_THEME=off` disables theme loading, matching default ttfx colours on `#000000` (while still honouring an explicit `--background #rrggbb`).
- If `colors.toml` is missing or cannot be parsed, the screensaver silently falls back to default ttfx colours on `#000000`.

## Build and test

Building needs Rust, `pkg-config` and libxkbcommon. Running it needs a compositor with `wlr-layer-shell`, such as Hyprland, and a monospace font: JetBrains Mono Nerd Font, or the closest monospace font `fc-match` finds.

```bash
make                                  # build/rust/release/omarchy-launch-screensaver
make check                            # the test suite; needs no compositor
make benchmark                        # render benchmark, checked byte-for-byte against a full redraw
make install PREFIX="$HOME/.local"    # as $PREFIX/bin/omarchy-launch-screensaver, outside Omarchy's package
```

To release, bump the version in `Cargo.toml`, run `cargo update -p omarchy-launch-screensaver` so `Cargo.lock` agrees, commit both, tag `v<version>`, and publish a GitHub release for the tag that is neither a draft nor a prerelease. omarchy-pkgs picks up new releases and builds the package from source. [LEARNINGS.md](LEARNINGS.md) explains how rendering and presentation work.

## Credits

Written by [Tobi Lütke](https://github.com/tobi). Built on [ttfx](https://github.com/omacom/ttfx), [Smithay Client Toolkit](https://github.com/Smithay/client-toolkit) and [fontdue](https://github.com/mooman219/fontdue).

MIT; see [LICENSE](LICENSE).
