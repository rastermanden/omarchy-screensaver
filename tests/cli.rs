use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_omarchy-launch-screensaver"))
}

struct TempHome {
    root: PathBuf,
}

impl TempHome {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "omarchy-screensaver-test-{}-{}-{id}",
            std::process::id(),
            label
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn with_theme_contents(label: &str, contents: &str) -> Self {
        let home = Self::new(label);
        let dir = home.root.join(".local/state/omarchy/current/theme");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("colors.toml"), contents).unwrap();
        home
    }

    fn with_fixture(name: &str) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/themes")
            .join(name)
            .join("colors.toml");
        let contents = fs::read_to_string(&fixture)
            .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", fixture.display()));
        Self::with_theme_contents(name, &contents)
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run_headless(home: &Path, extra_args: &[&str], env_vars: &[(&str, &str)]) -> Output {
    let mut cmd = binary();
    cmd.env("HOME", home)
        .env_remove("OMARCHY_SCREENSAVER_THEME")
        .env_remove("SSAVER_DUMP")
        .args([
            "--headless",
            "--frames",
            "240",
            "--cols",
            "80",
            "--rows",
            "24",
            "--seed",
            "1",
            "--input",
            "assets/screensaver.txt",
        ])
        .args(extra_args);
    for (k, v) in env_vars {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

#[test]
fn help_describes_native_rust_contract() {
    let output = binary().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Rust + Wayland + ttfx"));
    assert!(stdout.contains("No terminal, Qt, C++, or ttfx child"));
    assert!(stdout.contains("--no-theme"));
    assert!(stdout.contains("--background"));
}

#[test]
fn seeded_headless_render_has_content() {
    let home = TempHome::new("seeded");
    let output = binary()
        .env("HOME", home.path())
        .args([
            "--headless",
            "--frames",
            "80",
            "--effect",
            "print",
            "--cols",
            "40",
            "--rows",
            "12",
            "--seed",
            "1",
            "--input",
            "assets/screensaver.txt",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("frames=80 cells=40x12"));
    assert!(stdout.contains("backend=rust"));
    assert!(!stdout.contains("non_space=0"));
}

#[test]
fn headless_render_survives_closed_standard_streams() {
    let home = TempHome::new("closed-streams");
    let status = binary()
        .env("HOME", home.path())
        .args([
            "--headless",
            "--frames",
            "10",
            "--effect",
            "print",
            "--cols",
            "40",
            "--rows",
            "12",
            "--seed",
            "1",
            "--input",
            "assets/screensaver.txt",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn invalid_argument_returns_usage_error() {
    let output = binary().arg("--not-an-option").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown arg --not-an-option"));
}

#[test]
fn invalid_background_returns_usage_error() {
    let output = binary().args(["--background", "invalid"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--background expects"));
}

#[test]
fn headless_frames_follow_omarchy_theme_palettes() {
    // `wipe` default final-gradient-stops are #833ab4, #fd1d1d, #fcb045.
    let default_stops = [
        "\x1b[38;2;131;58;180m",
        "\x1b[38;2;253;29;29m",
        "\x1b[38;2;252;176;69m",
    ];
    let cases = [
        (
            "tokyo-night",
            "\x1b[38;2;122;162;247m",
            "bg=#000000",
            "bg=#1a1b26",
        ),
        (
            "gruvbox",
            "\x1b[38;2;125;174;163m",
            "bg=#000000",
            "bg=#282828",
        ),
        (
            "catppuccin-latte",
            "\x1b[38;2;30;102;245m",
            "bg=#eff1f5",
            "bg=#eff1f5",
        ),
        (
            "white",
            "\x1b[38;2;110;110;110m",
            "bg=#ffffff",
            "bg=#ffffff",
        ),
    ];

    for (theme_name, accent_sgr, auto_bg, theme_bg) in cases {
        let home = TempHome::with_fixture(theme_name);
        let output = run_headless(
            home.path(),
            &["--effect", "wipe"],
            &[("SSAVER_DUMP", "ansi")],
        );
        assert!(
            output.status.success(),
            "{theme_name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.contains(auto_bg),
            "{theme_name}: expected auto background '{auto_bg}' in output"
        );
        assert!(
            stdout.contains(accent_sgr),
            "{theme_name}: expected accent '{accent_sgr}' in headless frame"
        );
        for default_sgr in default_stops {
            assert!(
                !stdout.contains(default_sgr),
                "{theme_name}: unexpected default ttfx wipe stop '{default_sgr}'"
            );
        }

        // `--background theme` always resolves to the theme background.
        let themed_bg_out = run_headless(
            home.path(),
            &["--effect", "wipe", "--background", "theme"],
            &[("SSAVER_DUMP", "ansi")],
        );
        assert!(themed_bg_out.status.success());
        let themed_bg_stdout = String::from_utf8(themed_bg_out.stdout).unwrap();
        assert!(
            themed_bg_stdout.contains(theme_bg),
            "{theme_name}: expected theme background '{theme_bg}'"
        );
        assert!(themed_bg_stdout.contains(accent_sgr));

        // `--background black` keeps #000000 even for light themes while preserving themed fg.
        let black_bg_out = run_headless(
            home.path(),
            &["--effect", "wipe", "--background", "black"],
            &[("SSAVER_DUMP", "ansi")],
        );
        assert!(black_bg_out.status.success());
        let black_bg_stdout = String::from_utf8(black_bg_out.stdout).unwrap();
        assert!(black_bg_stdout.contains("bg=#000000"));
        assert!(black_bg_stdout.contains(accent_sgr));
    }

    // Explicit hex background override (with theme, with --no-theme, with env off, and without colors.toml).
    let home = TempHome::with_fixture("tokyo-night");
    let custom_bg = run_headless(
        home.path(),
        &["--effect", "wipe", "--background", "#123456"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(custom_bg.status.success());
    assert!(
        String::from_utf8(custom_bg.stdout)
            .unwrap()
            .contains("bg=#123456")
    );

    let empty = TempHome::new("custom-bg-missing");
    let missing_hex = run_headless(
        empty.path(),
        &["--effect", "wipe", "--background", "#123456"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(missing_hex.status.success());
    let missing_hex_str = String::from_utf8(missing_hex.stdout.clone()).unwrap();
    assert!(missing_hex_str.contains("bg=#123456"));
    assert!(missing_hex_str.contains("\x1b[38;2;131;58;180m"));

    let no_theme_hex = run_headless(
        home.path(),
        &["--effect", "wipe", "--no-theme", "--background", "#123456"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(no_theme_hex.status.success());
    assert_eq!(no_theme_hex.stdout, missing_hex.stdout);

    let env_off_hex = run_headless(
        home.path(),
        &["--effect", "wipe", "--background", "#123456"],
        &[
            ("SSAVER_DUMP", "ansi"),
            ("OMARCHY_SCREENSAVER_THEME", "off"),
        ],
    );
    assert!(env_off_hex.status.success());
    assert_eq!(env_off_hex.stdout, missing_hex.stdout);

    // Light themes forced onto --background black must stay legible (no black-on-black).
    let white = TempHome::with_fixture("white");
    let white_black = run_headless(
        white.path(),
        &["--effect", "wipe", "--background", "black"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(white_black.status.success());
    let white_black_str = String::from_utf8(white_black.stdout).unwrap();
    assert!(white_black_str.contains("bg=#000000"));
    assert!(white_black_str.contains("\x1b[38;2;110;110;110m"));
    assert!(white_black_str.contains("\x1b[38;2;255;255;255m"));
    assert!(!white_black_str.contains("\x1b[38;2;0;0;0m"));

    let latte = TempHome::with_fixture("catppuccin-latte");
    let latte_black = run_headless(
        latte.path(),
        &["--effect", "wipe", "--background", "black"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(latte_black.status.success());
    let latte_black_str = String::from_utf8(latte_black.stdout).unwrap();
    assert!(latte_black_str.contains("bg=#000000"));
    assert!(latte_black_str.contains("\x1b[38;2;30;102;245m"));
    assert!(latte_black_str.contains("\x1b[38;2;239;241;245m"));
    assert!(!latte_black_str.contains("\x1b[38;2;76;79;105m"));
}

#[test]
fn missing_theme_and_opt_outs_match_baseline_byte_for_byte() {
    let empty_home = TempHome::new("baseline-empty");
    let baseline = run_headless(
        empty_home.path(),
        &["--effect", "wipe"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(baseline.status.success());
    let baseline_str = String::from_utf8(baseline.stdout.clone()).unwrap();
    assert!(baseline_str.contains("bg=#000000"));
    assert!(baseline_str.contains("\x1b[38;2;131;58;180m"));

    // `--no-theme` with dark theme present matches baseline byte-for-byte.
    let tokyo = TempHome::with_fixture("tokyo-night");
    let no_theme_dark = run_headless(
        tokyo.path(),
        &["--effect", "wipe", "--no-theme"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(no_theme_dark.status.success());
    assert_eq!(no_theme_dark.stdout, baseline.stdout);

    // `--no-theme` with light theme present matches baseline byte-for-byte.
    let latte = TempHome::with_fixture("catppuccin-latte");
    let no_theme_light = run_headless(
        latte.path(),
        &["--effect", "wipe", "--no-theme"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(no_theme_light.status.success());
    assert_eq!(no_theme_light.stdout, baseline.stdout);

    // `OMARCHY_SCREENSAVER_THEME=off` matches baseline byte-for-byte.
    let env_off = run_headless(
        tokyo.path(),
        &["--effect", "wipe"],
        &[
            ("SSAVER_DUMP", "ansi"),
            ("OMARCHY_SCREENSAVER_THEME", "off"),
        ],
    );
    assert!(env_off.status.success());
    assert_eq!(env_off.stdout, baseline.stdout);

    // Garbled `colors.toml` falls back silently and matches baseline byte-for-byte.
    let garbled = TempHome::with_theme_contents("garbled", "not valid toml\naccent = ???\n");
    let garbled_out = run_headless(
        garbled.path(),
        &["--effect", "wipe"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(garbled_out.status.success());
    assert_eq!(garbled_out.stdout, baseline.stdout);

    // Garbled multibyte `colors.toml` must not panic and must match baseline byte-for-byte.
    let multibyte = TempHome::with_theme_contents(
        "multibyte",
        "mode = \"dark\"\nbackground = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"──\"\n",
    );
    let multibyte_out = run_headless(
        multibyte.path(),
        &["--effect", "wipe"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(
        multibyte_out.status.success(),
        "{}",
        String::from_utf8_lossy(&multibyte_out.stderr)
    );
    assert_eq!(multibyte_out.stdout, baseline.stdout);
}

#[test]
fn themed_colorshift_and_synthgrid_render_headlessly() {
    let tokyo = TempHome::with_fixture("tokyo-night");
    let colorshift = run_headless(
        tokyo.path(),
        &["--effect", "colorshift", "--frames", "1"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(
        colorshift.status.success(),
        "{}",
        String::from_utf8_lossy(&colorshift.stderr)
    );
    let stdout = String::from_utf8(colorshift.stdout).unwrap();
    // Tokyo Night red (#f7768e) should appear in colorshift's themed rainbow, not ttfx's default #e81416.
    assert!(stdout.contains("\x1b[38;2;247;118;142m"));
    assert!(!stdout.contains("\x1b[38;2;232;20;22m"));

    // synthgrid uses --grid-gradient-stops and --text-gradient-stops; verify it uses theme stops.
    let synthgrid = run_headless(
        tokyo.path(),
        &["--effect", "synthgrid", "--frames", "60"],
        &[("SSAVER_DUMP", "ansi")],
    );
    assert!(
        synthgrid.status.success(),
        "{}",
        String::from_utf8_lossy(&synthgrid.stderr)
    );
    let synthgrid_out = String::from_utf8(synthgrid.stdout).unwrap();
    assert!(
        synthgrid_out.contains("\x1b[38;2;122;162;247m")
            || synthgrid_out.contains("\x1b[38;2;192;202;245m"),
        "expected Tokyo Night theme colours in synthgrid frame"
    );
    assert!(!synthgrid_out.contains("\x1b[38;2;204;0;204m"));
}
