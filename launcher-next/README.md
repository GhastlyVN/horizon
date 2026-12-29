# Horizon Next

Launcher mới cho Horizon (bản Ely.by Nightly), Windows x64, Rust + eframe, giao diện tiếng Việt.

    cargo run --release

Yêu cầu: Windows x64, Rust toolchain (MSVC) + Visual Studio Build Tools (Desktop development with C++), Java 25 và Minecraft Java Edition của bạn (đúng phiên bản trong `PLAY.txt`).

## Tính năng

- **Chơi (tab Chơi)**: chọn Nightly mới nhất hoặc phiên bản đã cài (Nightly / build native), chọn hồ sơ chính hoặc modpack, mức hiệu năng (giữ nguyên / cân bằng / hiệu năng) và giới hạn RAM. Lần đầu chơi tự tải `server.jar` đúng phiên bản, chạy `horizon-prepare` và `sounds`; `.prepared` nằm trong thư mục phiên bản.
- **Tài khoản Ely.by**: đăng nhập bằng OAuth2 Device Code (mở `account.ely.by/device`, nhập mã; không nhập mật khẩu vào launcher). Lưu refresh token + hồ sơ trong `config.json` của launcher; tự làm mới token khi hết hạn; đăng xuất xoá hồ sơ đã lưu. Phiên game truyền qua stdin (`--session-stdin`, `user_type: elyby`), không ghi access token ra đĩa.
- **Add-on**: tải danh mục registry (`mod`, `resourcepack`, `shader`), tìm theo tên/mã/mô tả/thẻ, cài/cập nhật/gỡ; phát hiện bản mới; bật/tắt mod bằng `horizon-mods.txt`. File mod lưu dạng `<id>.hmod`; SHA-256 được kiểm tra trước khi cài. `addons.json` ghi phiên bản/đã cài.
- **Modpack**: cài `.hpack` từ registry vào hồ sơ riêng `packs/<id>/home` (mod tải theo đúng version + SHA-256 trong manifest, `horizon-mods.txt` theo cờ `on`, overrides chỉ cho `options.txt`, `horizon-graphics.txt`, `horizon-extras.txt`, `resourcepacks/<tên>.zip`, `horizon-mods/.horizon-mod-data/<mod đã khai báo>/`). Cập nhật giữ cấu hình và thế giới của người chơi; gỡ modpack xoá hồ sơ riêng.
- **Server**: danh sách server riêng của launcher (thêm/xoá, kiểm tra địa chỉ); "Chơi ngay" mở game với `--quickPlayMultiplayer HOST[:PORT]`, không sửa danh sách server trong game.
- **Build native mod (tab Build)**: build trên GitHub Actions (repo private `horizon-mod-builds` của người dùng, template `Horizon-Native-Instance-Builder` nhánh `experiment/launcher-mods`), theo dõi run, tải artifact `horizon-native-windows`, cài thành phiên bản `native-*` và chọn sẵn để chơi. Cần OAuth App có Device Flow và biến `HORIZON_GITHUB_CLIENT_ID`. Ngoài ra còn build cục bộ bằng `horizon-launcher.exe` hiện có (`native-build`, cần Rust + C++ trên máy).
- **Cập nhật & dọn dẹp**: kiểm tra Nightly mới nhất, xác minh `SHA256SUMS` bằng chữ ký Ed25519 (2 khóa nhúng) trước khi tải/cài; xoá từng phiên bản hoặc dọn các bản Nightly cũ (giữ bản mới nhất và bản đang chọn).
- **Cài đặt & nhật ký**: thư mục `.minecraft`, mở thư mục dữ liệu (`%LOCALAPPDATA%\HorizonNext`), nhật ký hoạt động.

## Ghi chú

- File `.hmod` là đầu vào build; `.hnmod` là định dạng cũ chỉ dùng kiểm tra/lưu trữ, không dùng để build.
- Launcher không có tính năng AI/agent: không truyền `--control` và tự bỏ biến `HORIZON_CONTROL` khi mở game.
- Build native trên GitHub phụ thuộc template HNIB ở nhánh `experiment/launcher-mods` (và repo private `horizon-mod-builds`) cho đến khi được gộp/chuyển chính thức.
- Thay đổi so với launcher cũ: không còn đăng nhập bằng mật khẩu Ely.by; phiên dùng OAuth2 Device Code. Bản build local của `horizon-launcher.exe` cũ ghi vào thư mục dữ liệu của launcher cũ, không tự hiện trong danh sách phiên bản của Horizon Next.
