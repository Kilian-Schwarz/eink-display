# Contributing

To report a bug or ask for a feature, use the templates under "Issues". Please do not attach photos of people, Wi-Fi names or calendar addresses; everything there is public.

Open an issue before writing larger amounts of code, otherwise you may build something that does not fit.

## Rights in contributions

With a pull request you declare:

- The contribution is your own, or you are allowed to pass it on. You name anything from others with its origin and license. We cannot accept code under the GPL.
- Kilian Schwarz may use, change and distribute your contribution without limits of time or place, under the license of this project and under other licenses, including commercial ones. You keep the copyright.

Nothing is merged without the box for this being ticked in the pull request.

## Before the pull request

`cargo clippy --locked --workspace --all-targets -- -D warnings -A clippy::result_large_err -A clippy::type_complexity` and `cargo test --locked --workspace` must pass. New packages: run `python3 packaging/lizenzen.py` afterwards. Texts of the user interface are in German.
