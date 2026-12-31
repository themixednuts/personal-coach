# Personal Coach

A self-hosted coach for one person: today's schedule, training, food, money and career in one place, with the data on your own machine.

**Status: early and unreleased.** There are no releases yet. A new version updates your database and keeps your data. The Money area hasn't been used with a real budget, so don't connect one.

## What's here

| Path                  | What it is                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------- |
| `crates/coach-core`   | Domain rules in plain Rust: training plans, nutrition, recipes, schedule and the shared list of actions |
| `crates/coach-server` | The API: axum, drizzle-rs and SQLite                                                                    |
| `crates/coach-client` | Offline copy, outbox and sync for the apps                                                              |
| `src`                 | The web app: SvelteKit and Effect                                                                       |
| `coach-apple`         | A small test app for building and signing on an iPhone without a Mac                                    |

Numbers are measured, entered or calculated from a named source. When something isn't known, the app says so instead of guessing.

## Run it locally

You need the Rust version in `rust-toolchain.toml` and [Vite+](https://viteplus.dev) (`vp`), which also manages Node.js and the package manager.

```sh
vp install
cargo run -p coach-server
```

In a second terminal:

```sh
vp dev
```

The API listens on `127.0.0.1:4330` and keeps its data in `.coach-data/`. Set options as environment variables; `.env.example` lists them.

**Don't expose the API directly to a network.** Set the same long, random `COACH_INTERNAL_TOKEN` for the API and the web app before putting either behind a proxy.

### Apple Health and widgets on an iPhone

A free App Store app, [Actually Free Health Data](https://github.com/elijahmurray/actually-free-health-data), can send weight, workouts, sleep, heart rate and activity to one API path, `/v1/health/import`, with a key that can only add that data. Apple's Shortcuts app can send weight and workouts too. The free app [Scriptable](https://scriptable.app) shows the day as a widget: it reads one other path, `/v1/glance`, with a key that can only read that. With [Tailscale](https://tailscale.com), serve those two paths beside the web app and nothing else of the API:

```sh
tailscale serve --bg http://127.0.0.1:4320
tailscale serve --bg --set-path=/v1/health/import http://127.0.0.1:4330/v1/health/import
tailscale serve --bg --set-path=/v1/glance http://127.0.0.1:4330/v1/glance
```

The first line is wherever your web app listens. **Settings › Apple Health** and **Settings › iPhone widget** have the steps for the iPhone. **Train › Health** shows each day, and has a page to print for a doctor's visit.

## Updating

A new version updates the database the first time it starts. Before that, it copies the database beside
the original, as `coach.before-<update>.sqlite3`, and checks the copy. The last three copies are kept.

If an update fails, it is undone: the message says so and where the copy is, and the version you used
before still works. An older version won't open a database that a newer one has updated.

To go back to an older version, stop the server and replace the database with the copy from before the
update. Anything you entered since then isn't in it.

## Change the database

Edit `crates/coach-server/src/schema.rs` and build. The build writes a new migration to
`crates/coach-server/drizzle/`; commit it together with `migrations.lock`. Earlier migrations never change,
and the build fails if one was edited or removed. When a table or column could have been renamed, the build
asks for a hint in `build.rs`.

`cargo test` updates a database made by an earlier version, with rows in every table, and fails if any of them
is lost or changed.

## Check your changes

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
vp run check
vp test
```

The web app's contracts are tested against answers recorded from the real server, in
`crates/coach-server/tests/fixtures/contracts/`. `cargo test` fails when an answer changes. If you meant
to change it, record the answers again, run `vp test`, and review the diff:

```sh
cargo test -p coach-server --locked write_contract_fixtures -- --ignored
```

## Licence

[AGPL-3.0-or-later](LICENSE).

Bundled third-party material keeps its own terms, listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): exercise data from [free-exercise-db](https://github.com/yuhonas/free-exercise-db) (Unlicense), and exercise clips that are CC0 or MIT, credited in `crates/coach-server/catalog/exercise-clips.json`. Recipes and food data from other sources are downloaded when you turn them on and aren't part of this repository.
