class Ruytdl < Formula
  desc "Fast Ratatui TUI dashboard and ruytdl Rust CLI for yt_downloader"
  homepage "https://github.com/Aaravshah2907/yt_downloader"
  url "https://github.com/Aaravshah2907/yt_downloader/archive/refs/tags/v0.2.8.tar.gz"
  sha256 "4d4fc7f695aa5d92e30904a4006e697e16d045ca92b1b1156fcfad95e6f761af"
  license "MIT"

  depends_on "rust" => :build
  depends_on "ffmpeg"
  depends_on "yt-dlp"

  def install
    system "cargo", "install", *std_cargo_args(path: "tui")
    bin.install_symlink bin/"pyytdl-tui" => "ruytdl-tui"
    pkgshare.install "edit_metadata.sh" if File.exist?("edit_metadata.sh")
    pkgshare.install "scripts/strip_sponsorblock_all.sh" if File.exist?("scripts/strip_sponsorblock_all.sh")
    generate_completions_from_executable(bin/"ruytdl", "--completions")
  end

  test do
    assert_match "0.2.8", shell_output("#{bin}/ruytdl --version")
    assert_match "ruytdl", shell_output("#{bin}/ruytdl --help")
    assert_match "0.2.8", shell_output("#{bin}/pyytdl-tui --version")
  end
end
