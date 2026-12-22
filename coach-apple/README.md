# Coach Probe: the iPhone signing test

A tiny app that proves we can build an iPhone app without a Mac and install it from Windows with a
free Apple Account. It has four checks: the Rust core, Apple Health, LiDAR and your server.

## First install

You need the iPhone, its cable and this PC.

1. **Make a second Apple Account, only for signing.** Create it at <https://account.apple.com> with
   an email address you don't use for Apple, and add your phone number for its codes. Don't sign the
   iPhone in to it. Then sign in once at <https://developer.apple.com/account> and accept the free
   agreement. Don't join the paid program.
2. **Install iTunes** from <https://apple.co/ms>. It contains the driver that lets Windows see the
   iPhone.
3. **Install iloader 2.4.5.** Download `iloader-windows-x64.msi` only from
   <https://github.com/nab138/iloader/releases/tag/v2.4.5>.
4. **Get the app.** On GitHub, open **Actions → Apple probe → Run workflow**. When it finishes, open
   the run and download `CoachProbe.ipa`. Keep this file, because you need it every week.
5. **Connect the iPhone**, unlock it and tap **Trust**.
6. **Open iloader**, sign in with the second account, type the code Apple sends, and select the
   iPhone.
7. Choose **Import IPA** and pick `CoachProbe.ipa`.
8. **Turn on Developer Mode** on the iPhone: **Settings → Privacy & Security → Developer Mode**. The
   phone restarts and asks again. The switch only appears after the phone has been connected to a
   tool like this. If the install stopped because of it, repeat step 7.
9. **Trust the account** on the iPhone: **Settings → General → VPN & Device Management**, tap the
   second account, then **Trust**. The phone needs internet for this.
10. Open **Coach Probe**, run each check and take a screenshot.

If Apple refuses the sign-in or says the account is locked, stop. Don't keep retrying, because wrong
attempts lock accounts. Never run a "fix" script from a comment on iloader's issue page: at least one
there is malware.

### What to expect

| Check        | Expected result                                                                                                                |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------ |
| Rust         | Pass                                                                                                                           |
| Apple Health | **Fail**, "Missing com.apple.developer.healthkit entitlement", with the normal iloader. Pass with our patched one (see below). |
| LiDAR        | Pass on an iPhone Pro                                                                                                          |
| Server       | Pass, with an HTTP status, when the phone can reach the address                                                                |

For the server check, type an address the phone can reach, such as the PC's Tailscale address, with
Tailscale on. `127.0.0.1` means the phone itself, so it won't work.

## Every week

The app stops opening 7 days after it was signed. The exact time is under **This install**.

1. Before then, connect the iPhone and open iloader.
2. Choose **Import IPA** and pick the same `CoachProbe.ipa`, with the same account.
3. Open the app. **Stops opening** should show a later date, and your server address should still be
   filled in.

Don't delete the app first: that deletes its data. If it has already expired, the same steps bring it
back.

## The Health patch

The normal iloader never asks Apple to allow Health for an app. `signing/isideload-healthkit.patch`
adds that request to the library iloader 2.4.5 uses (`nab138/isideload` at `72047a9`, MIT). Build
iloader `v2.4.5` against it from `src-tauri`:

```
cargo build --release --config "patch.crates-io.isideload.path='<isideload checkout>/isideload'"
```

Sign the same IPA with the same account, and it replaces the installed app.

## For developers

- `probe-core/` is the Rust side. It is its own workspace and calls `coach-core`. Test it with
  `cargo test` in that folder.
- `scripts/build-rust.sh` builds it for iPhone and writes the Swift bindings to `Generated/`.
- `project.yml` is the XcodeGen project. `.github/workflows/apple-probe.yml` builds everything.
- If `probe-core/Cargo.lock` is ever lost, copy the root `Cargo.lock` over it. A fresh one can't be
  made, because `serde 1.0.229`, which `coach-core` pins, was withdrawn from crates.io.
