cask "oxidizedbasic" do
  version "0.5.0"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 "4db0fca174399fcd9c7fb03c55f5cf0b59f8b4f47560fbeadb27e2d8a663040e"

  url "https://github.com/kdekorte/OxidizedBASIC/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/kdekorte/OxidizedBASIC"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
