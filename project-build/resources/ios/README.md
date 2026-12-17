# Running on iPhone

1. Copy the complete folder to your Mac. Install Xcode 27 or later, open it once and install iOS support.
2. If the folder contains `build-player.sh`, this is a pre-release source build. Install stable Rust with rustup. In Terminal, change to this folder and run `bash build-player.sh`. A regular kit already includes the library.
3. Open `Game.xcodeproj`. In Xcode Settings → Apple Accounts, sign in with your Apple Account.
4. Select the Game target → Signing & Capabilities. Enable automatic signing and select your team. Replace the bundle identifier with a unique reverse-domain name if prompted.
5. Connect and unlock your iPhone, trust the Mac and select it as the run destination. Enable Developer Mode under Settings → Privacy & Security when requested. Restart and confirm.
6. Press ⌘R. This ARM64 build targets physical iPhones running iOS 27 or newer.

If the export includes `Game.entitlements`, enable Game Center for the same bundle ID in your developer account and configure the IDs in App Store Connect. Test authentication, switching accounts, achievements and scores on the device.

Re-export to a new folder to keep changes made in Xcode.
