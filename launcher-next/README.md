# Horizon Next (thử nghiệm)

Windows x64. Cần Java 25 và Minecraft Java Edition của bạn (đúng phiên bản trong PLAY.txt).

    cargo run --release

- Build local: cần horizon-launcher.exe (bản hiện tại) và toolchain mà `native-build` yêu cầu.
- Build trên GitHub: tạo một OAuth App có bật Device Flow, đặt `HORIZON_GITHUB_CLIENT_ID`.
  Quyền xin là `repo workflow` (đọc/ghi mọi repo của người dùng). Repo `horizon-mod-builds` được tạo ở chế độ private.
- AI: launcher không có tính năng AI và không bật `--control` của game.
- Add-on: cài/cập nhật/gỡ mod, resource pack, shader pack; mod `.hmod` được bật trong `horizon-mods.txt`.
- Chưa có: làm mới đăng nhập, modpack, server, tự nạp bản build từ GitHub.
