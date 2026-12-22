# Coach Probe: the iPhone signing test

A tiny app that proves we can build an iPhone app without a Mac and install it from Windows with a
free Apple Account. It has four checks: the Rust core, Apple Health, LiDAR and your server.

## First install

You need the iPhone, its cable and this PC.

1. **Choose the Apple Account to sign with.** Your own account is fine, and there's nothing extra to
   set up. The trade-off is that you type its password into a tool Apple didn't make, and Apple has
   blocked some free accounts from signing apps; a second account keeps those risks away from your
   main one. Sign in once at <https://developer.apple.com/account> and accept any agreement it shows.
   You don't need the paid program.
2. **Install iTunes** from <https://www.apple.com/itunes/download/win64>. It comes with Apple Mobile
   Device Support, the driver that lets Windows see the iPhone. The installer, `iTunes64Setup.exe`,
   can skip that part, so [check it](#if-windows-cant-see-the-iphone).
3. **Install iloader 2.4.5.** Download `iloader-windows-x64.msi` only from
   <https://github.com/nab138/iloader/releases/tag/v2.4.5>.
4. **Get the app.** On GitHub, open **Actions → Apple probe → Run workflow**. When it finishes, open
   the run and download `CoachProbe.ipa`. Keep this file, because you need it every week.
5. **Connect the iPhone**, unlock it and tap **Trust**.
6. **Open iloader**, sign in with that account, type the code Apple sends, and select the iPhone.
7. Choose **Import IPA** and pick `CoachProbe.ipa`.
8. **Turn on Developer Mode** on the iPhone: **Settings → Privacy & Security → Developer Mode**. The
   phone restarts and asks again. The switch only appears after the phone has been connected to a
   tool like this. If the install stopped because of it, repeat step 7.
9. **Trust the account** on the iPhone: **Settings → General → VPN & Device Management**, tap your
   account, then **Trust**. The phone needs internet for this.
10. Open **Coach Probe**, run each check and take a screenshot.

If Apple refuses the sign-in or says the account is locked, stop, even if iloader suggests trying
again. Wrong attempts lock accounts. Never run a "fix" script from a comment on iloader's issue page:
at least one there is malware.

### If Windows can't see the iPhone

Open **Settings → Apps → Installed apps** and look for **Apple Mobile Device Support**. If iTunes is
there but that isn't, the iTunes installer skipped it. To add it:

1. In PowerShell, go to the folder with the installer and unpack it:

   ```
   .\iTunes64Setup.exe /extract C:\iTunesParts
   ```

2. Open `AppleMobileDeviceSupport64.msi` from that folder and install it.
3. Unplug the iPhone, plug it back in, unlock it and tap **Trust**.

In the Windows **Services** app, **Apple Mobile Device Service** should now be running.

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
adds that request to the library iloader 2.4.5 uses, and changes nothing else. To build it:

1. Check out `nab138/iloader` at `v2.4.5` and `nab138/isideload` at `72047a9`, and apply the patch to
   isideload.
2. Save this as `health.json`. It gives the patched copy its own name and data folder, and turns off
   the updater, which would replace it with the normal iloader:

   ```json
   {
     "productName": "iloader HEALTH PATCH",
     "identifier": "personal.coach.iloader-health",
     "app": { "windows": [{ "title": "iloader + HEALTH PATCH", "width": 800, "height": 600 }] },
     "plugins": { "updater": { "pubkey": "", "endpoints": [] } },
     "bundle": { "active": false, "createUpdaterArtifacts": false }
   }
   ```

3. In the iloader folder, with Rust and Bun installed:

   ```
   bun i --frozen-lockfile
   bunx tauri build --no-bundle --config <folder>/health.json -- --config "patch.crates-io.isideload.path='<isideload checkout>/isideload'"
   ```

The result is `src-tauri/target/release/iloader.exe`. It needs no installer. Close the normal iloader
before you open it, because both use the same entries in Windows Credential Manager.

Sign the same IPA with the same account, and it replaces the installed app.

## For developers

- `probe-core/` is the Rust side. It is its own workspace and calls `coach-core`. Test it with
  `cargo test` in that folder.
- `scripts/build-rust.sh` builds it for iPhone and writes the Swift bindings to `Generated/`.
- `project.yml` is the XcodeGen project. `.github/workflows/apple-probe.yml` builds everything.
