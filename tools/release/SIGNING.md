# Signing a release

`tools/release/make.sh` makes the whole release: it builds the app, signs it, has it checked by Apple, attaches Apple's ticket and packs it into `dist/release/`. It publishes nothing. AGENTS.md has the steps before and after. This file is about what has to be on the Mac for it.

## What it needs

1. A **Developer ID Application** certificate **with its private key**, in the login keychain. The certificate alone, a `.cer` file, signs nothing.
2. The **login for Apple's notary**, saved in the keychain under the name `OpenCross`.

This shows whether both are there:

```sh
security find-identity -v -p codesigning                     # a line with "Developer ID Application"
xcrun notarytool history --keychain-profile "OpenCross"      # "Successfully received submission history."
```

`make.sh` finds both by itself and stops before the build when one is missing. With several such certificates it asks for one: `OC_SIGN_AS=<the hash in front of it> tools/release/make.sh`. `--unsigned` makes a release without both, which macOS refuses to open until a person allows it in System Settings.

## Setting it up

### The certificate

**From a copy:** open the `.p12` file, type its password, and add it to the login keychain. It holds the certificate and the key. To make such a copy, choose the certificate under My Certificates in Keychain Access, then File, Export Items. (Not tried yet.)

**A new one**, also when the old one has expired. `security find-identity` without `-v` still lists an expired one.

1. In Keychain Access, choose Certificate Assistant, Request a Certificate From a Certificate Authority, and save the request to disk. This makes the private key, which stays in the keychain of this Mac.
2. The **Account Holder** of the Apple team opens https://developer.apple.com/account/resources/certificates, makes a certificate of the kind Developer ID Application from the request, chooses the G2 intermediate, and sends back the `.cer` file.
3. Add it on the same Mac: `security import <file>.cer -k ~/Library/Keychains/login.keychain-db`

What was released before keeps opening after the certificate has expired, because its signatures carry a timestamp. Don't revoke the old one when you replace it: macOS would then refuse those releases.

### The notary login

It takes an API key of the team from App Store Connect, under Users and Access, Integrations: the `.p8` file, its key ID, and the issuer ID above the list. Apple lets the file be downloaded only once.

```sh
xcrun notarytool store-credentials "OpenCross" --key <file>.p8 --key-id <key ID> --issuer <issuer ID>
```

This also tries the login. Without the issuer ID, Apple answers a team key with `401 Unauthenticated`.

## What can go wrong

- **`find-identity` lists the certificate, but not with `-v`.** Apple's intermediate certificate is missing. Load it, compare its SHA-256 with the one here, and add it. No trust setting has to be changed.

  ```sh
  curl --fail -O https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
  shasum -a 256 DeveloperIDG2CA.cer      # f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a
  security import DeveloperIDG2CA.cer -k ~/Library/Keychains/login.keychain-db
  ```
- **No certificate and no login are found, though both are there.** `tools/env.sh` changes `HOME`, and macOS looks for the keychain in it. Run the commands above in a shell without `env.sh`. The scripts use the real home folder for them.
- **The certificate is found and the login is not, though it was there before.** The screen of the Mac is locked. macOS hands out the login only while it is unlocked, so leave it unlocked until `make.sh` has finished.
- **Signing seems to hang.** macOS can ask in a window whether `codesign` may use the key. Somebody has to type the password of the Mac there. With Always Allow it does not ask again.
- **Apple does not accept the app.** `make.sh` shows Apple's reasons. Correct them and run it again.
- **Apple takes long.** The ID of the submission is in the output: `xcrun notarytool info <ID> --keychain-profile "OpenCross"`.

The key, the certificate, the request, the IDs and Apple's logs never go into the repository. The name in the certificate is in the signature of every release, where anybody can read it.
