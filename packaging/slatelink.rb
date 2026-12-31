cask "slatelink" do
  version "0.1.0"
  sha256 :no_check # Replace with sha256sum dist/SlateLink-0.1.0.dmg on release

  url "https://slatelink.app/releases/SlateLink-#{version}.dmg"
  name "SlateLink"
  desc "Zero-cloud local Mac display, trackpad, stylus, and macro deck companion"
  homepage "https://slatelink.app"

  livecheck do
    url "https://slatelink.app/appcast.xml"
    strategy :sparkle, &:short_version
  end

  depends_on macos: ">= :sonoma"
  app "SlateLink.app"

  zap trash: [
    "~/Library/Application Support/SlateLink",
    "~/Library/Preferences/com.slatelink.app.plist",
  ]
end
