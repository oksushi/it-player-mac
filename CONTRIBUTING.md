# Contributing to IT Player for Mac

Small fixes, documentation improvements and playback tests are welcome.
For a large change, [open an issue](https://github.com/oksushi/it-player-mac/issues/new/choose)
first so we can discuss how it fits a read-only player.

## Send a pull request

1. Fork the repository, clone your fork and make a branch from `main`.
2. Keep the change focused. Include a regression test for a bug when possible.
3. Run the relevant checks below. Documentation changes need no local build.
4. Open a pull request against `oksushi/it-player-mac:main`. Describe the change
   and how to verify it. The PR title becomes the squash commit title.

## Check your changes

Use stable Rust with rustfmt and Clippy, Python 3, and the Xcode Command Line
Tools on macOS. Run these commands from the repository root.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
native/package.sh
```

The tests exercise the mixer without an audio device. For playback or UI
changes, also try the [player controls](README.md#build-and-play) with the
bundled demo. Include your macOS version and chip in the PR. If you cannot
run a check, tell us which one. A maintainer may need to approve the first
CI run from your fork.

## Music and source code

Use the [generated demo](demo/mod.rs) or a minimal synthetic example for
tests. Keep personal modules, samples, recordings and private paths out of
the repository and public reports. Submit only material you can share under
the applicable [license](LICENSE). Preserve third-party notices and update
[NOTICE.md](NOTICE.md) when changing vendored code or its attribution.

For suspected security problems, follow [SECURITY.md](SECURITY.md).
