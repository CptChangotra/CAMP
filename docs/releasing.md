# Making a release

1. Set the version and try the build: `scripts/release.sh 0.2.0`. It updates `Cargo.toml` and `Cargo.lock`, then builds the Mac zip and cask.
2. Commit, then push a tag: `git tag v0.2.0 && git push origin main v0.2.0`. The Release workflow builds the installers for every system and attaches them to a draft release.
3. Check the draft and publish it.
4. Download `camp.rb` from the release. It has the checksum of that release's zip. Copy it to `Casks/camp.rb` in the `homebrew-tap` repository and push.
5. Send the release to winget, see below.
6. Point the website's Linux commands and Windows links at the new version: in `site/index.html`, change the `releases/download/` URLs (the tag and the file name), then push.

To publish from your own Mac without waiting, commit the cask that step 1 updated, push, and run `gh release create v0.2.0 dist/camp-0.2.0-macos.zip dist/camp-0.2.0-macos.zip.sha256`. The workflow then adds the Linux, Windows and winget files to that release and leaves your zip alone. In this case, copy `packaging/homebrew/camp.rb` to the tap instead. The checksum belongs to that exact zip, so don't mix the two.

## A second build

For a small fix without a new version number, run `scripts/release.sh 0.2.0 2`. Commit and push it, then:

1. Rebuild the Linux and Windows files, and wait for the workflow to finish: `gh workflow run release.yml -f tag=v0.2.0`
2. Then add the Mac files: `gh release upload v0.2.0 dist/camp-0.2.0-build2-macos.zip dist/camp-0.2.0-build2-macos.zip.sha256`. Their name is what tells every installed copy about the new build, so they go last.
3. Copy `packaging/homebrew/camp.rb` to the tap. Its version becomes `0.2.0,2`, which Homebrew sees as an update.
4. Send the new `winget.zip` to winget as in step 3 below. The rebuild replaces `setup.exe`, so the checksum winget has for this version no longer matches.

## winget

winget installs from Microsoft's public list, [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs), so every version needs a pull request there. Do this after the GitHub release is published, because their checks download the installer from it.

1. Download `camp-<version>-winget.zip` from the release and unpack it. `scripts/winget.sh` made it, with the installer's checksum inside.
2. On a Windows PC, try it. The first command needs an administrator terminal, once.
   ```powershell
   winget settings --enable LocalManifestFiles
   winget validate --manifest manifests\c\CptChangotra\CAMP\<version>
   winget install --manifest manifests\c\CptChangotra\CAMP\<version>
   ```
3. Fork winget-pkgs, choose **Add file > Upload files** and drop the `manifests` folder in. Open a pull request titled `New package: CptChangotra.CAMP version <version>`, or `Update: CptChangotra.CAMP to <version>` later on.
4. The first time, a bot asks you to sign Microsoft's contributor agreement. Their checks and a reviewer do the rest.

## Trying a pull request

`scripts/install-pr.sh 12` builds pull request 12 and installs it as "CAMP PR", next to your normal CAMP. `scripts/install-pr.sh --remove` takes it off again.
