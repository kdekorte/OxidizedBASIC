cask "oxidizedbasic" do
  version "0.3.0"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 "2540d625a3c0d532df9efe18518522570d73681b0466788def95d0cf7e3eb232"

  url "https://github.com/kdekorte/OxidizedBASIC/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/kdekorte/OxidizedBASIC"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
