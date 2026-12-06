cask "oxidizedbasic" do
  version "0.2.0"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 "8cef9a09680778358c3250c139057b1ec1b27ef62cbff3d0caab0b3d5f66617b"

  url "https://github.com/kdekorte/OxidizedBASIC/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/kdekorte/OxidizedBASIC"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
