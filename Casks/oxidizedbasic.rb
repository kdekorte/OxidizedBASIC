cask "oxidizedbasic" do
  version "0.1.0"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 "fc3e7bc9f24d8122ba781205934bf0615018a6ada15ab17d505dc84e6a788d41"

  url "https://github.com/kdekorte/OxidizedBASIC/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/kdekorte/OxidizedBASIC"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
