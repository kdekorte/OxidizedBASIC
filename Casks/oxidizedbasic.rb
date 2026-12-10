cask "oxidizedbasic" do
  version "0.4.0"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 "0110cd2bb5bc968c01df21e516a7ede95b6e03d43b01e5dab67645d376cb8d5a"

  url "https://github.com/kdekorte/OxidizedBASIC/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/kdekorte/OxidizedBASIC"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
