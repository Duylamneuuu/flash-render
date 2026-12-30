# Khởi động FLASH trên Devin Cloud

Repo đã có bộ chia việc. GitHub Actions chỉ kiểm tra code và đồng bộ bảng việc. Để khởi động lại các phiên Cloud đã dừng, cần một lịch ở phía Devin. Không thêm API key của model vào repo.

## Cài một lần

1. Kết nối **Duylamneuuu/flash-render** với Devin Cloud. Kiểm tra quyền clone, push nhánh cùng repo, tạo PR và đọc CI. Chỉ cấp quyền merge cho người hoặc phiên được phép tích hợp. Không cấp quyền quản trị, secrets hay chỉnh workflow cho worker.
2. Trong môi trường Linux của repo, chuẩn bị Git với danh tính commit, Python 3.10+, Rust stable với rustfmt và clippy, FFmpeg có libx264, ffprobe và GitHub CLI nếu có. Clone đầy đủ lịch sử. Chạy `bash scripts/check.sh`, `git ls-remote origin HEAD` và `python3 scripts/worker.py status`. Nếu không có gh, dùng công cụ PR tích hợp sẵn của Devin. Không dán token vào prompt.
3. Trong [Devin Automations](https://docs.devin.ai/product-guides/scheduled-sessions), chọn **Create automation → Schedule → Custom schedule**. Tạo **một** lịch điều phối, mỗi 4 giờ, ví dụ `0 */4 * * *` theo giờ Việt Nam. Dùng prompt dưới đây. Chạy thử ngay lần đầu với một worker. Khi PR đầu tiên được kiểm chứng, tăng lên 10 worker. Tối đa 14 worker và 1 coordinator trong giới hạn gói thực tế. Nếu không có tính năng gọi phiên con, dùng phương án bên dưới.
4. Dừng hoặc tắt lịch cuối ngày **29/01/2027**. Nếu giao diện không có ngày kết thúc, đặt nhắc tắt thủ công. Mã chặn nhận việc sau hạn nhưng không thể ngăn Devin tính chi phí khởi động lịch còn bật. Không bật mua thêm usage tự động.

## Prompt điều phối duy nhất

```text
Operate the FLASH campaign in Duylamneuuu/flash-render. Use the connected cloud environment only. Do not create schedules or purchase additional usage. Stop at 2027-01-29 23:59:59 Asia/Ho_Chi_Minh, if .flash/PAUSE exists on origin/main, or if all 90 markers are merged. Read AGENTS.md, docs/CONTRACTS.md and docs/START.md from trusted main. Run python3 scripts/worker.py status. Never claim a card as coordinator.

First inspect open flash/* PRs and blocked cards. Review only trusted worker branches of this repository. Check the exact card, evidence, dependency markers, code diff, regression test, clean merge state and successful FLASH CI on the current head. Check each PR still integrates with main. You may squash merge verified scoped worker PRs that meet all checks under existing repo rules. Review small integration changes to src/main.rs or src/lib.rs and dependency additions (only serde, serde_json or png plus their normal lockfile changes) independently before merging. Require the owner for other shared changes, unexpected authors, changes to CI or queue rules, credentials, publishing or destructive operations. Never bypass branch protection, approval or CI. Skip drafts. Avoid duplicate PRs. When recovering a blocked branch, resolve its blocker and document the handoff. Never merge a blocked or partial task.

Use Devin's current list of active FLASH sessions and the queue status. On the first run launch just one pilot for 1-canvas. While the pilot is outstanding, review or resume it only. Once that card is on main, target 10 active workers. Raise to at most 14 only with confirmed capacity and a healthy review queue. Never exceed the available included usage, platform concurrency or 15 total sessions including coordinators. If capacity or active session count cannot be verified, do not fan out blindly. Use authorized SWE 2.1 if available. No nested fan-out. Count already running sessions, including ones started by a previous coordinator. Use one isolated full clone per worker. Dispatch only as many workers as there are ready/recover cards and free slots, one child per slot. Give each child the Worker prompt below, preferring different lanes. Do not launch a replacement for a branch with a healthy open PR. Handle returned PRs in small batches. Stop on insufficient quota rather than changing billing or accounts. Do not busy-wait. The next scheduled run resumes from Git. Report only actionable blockers, milestone completions and a short summary of merged, ready, busy and blocked counts.
```

## Worker prompt

```text
Work in a dedicated clean clone of Duylamneuuu/flash-render on Devin Cloud. Read AGENTS.md and docs/CONTRACTS.md from origin/main. Follow the work cycle exactly. Claim through python3 scripts/worker.py claim --lane canvas for the pilot, or python3 scripts/worker.py claim for normal work. Use a different --lane if assigned. Recover existing work instead of replacing it. Push checkpoints every 45 minutes or sooner. Test and finish, then open a same-repo PR using scripts/ship.py or Devin's native GitHub integration. Leave the PR for the coordinator unless explicitly authorized to use --land. Do not use --land for the pilot. Continue with another ready card only after handoff. Stop after 3 cards, 2 hours, an empty queue, a pause, loss of access or the campaign deadline. Do not spawn workers or change schedules.
```

## Nếu các gói Devin tách rời

Chạy một phiên thử trước. Khi đã xác nhận push và PR được, dùng cùng Worker prompt trên từng môi trường đã được cấp quyền hợp lệ. Đổi phần pilot thành normal work. Giữ riêng một phiên xét PR. Không chạy thêm lịch điều phối tự gọi phiên con nếu đã chia thủ công. Repo dùng Git để phân việc giữa các máy. Repo không đăng nhập hộ, gộp quota hoặc điều khiển các tài khoản khác. Nếu không có tự động hóa hoặc quyền tạo PR cùng repo, phải xử lý phần đó bên ngoài GitHub.

## Vận hành

- Xem [90 issue](https://github.com/Duylamneuuu/flash-render/issues), [PR](https://github.com/Duylamneuuu/flash-render/pulls), [CI](https://github.com/Duylamneuuu/flash-render/actions) và trạng thái hàng đợi từ lệnh status. Chỉ đóng issue chưa đủ để mở việc phụ thuộc.
- Tạm dừng bằng cách thêm file .flash/PAUSE trên main và tắt lịch Devin. Để giữ riêng một việc, thêm .flash/hold/1-canvas chẳng hạn. Xóa file tương ứng để mở lại. Các file này không hủy tiến trình đang chạy.
- Phiên mất kết nối để lại nhánh cũ. Sau 3 giờ kể từ commit gần nhất, nhánh được đánh dấu recover. Một worker mới nhận tiếp bằng cùng lệnh claim. Code chưa push không thể khôi phục qua GitHub.
- Công việc blocked cần coordinator xử lý. Khi đầu nhánh không còn commit [blocked], worker có thể tiếp tục sau thời gian chờ. Không xóa nhánh chưa merge. Nếu có PR hoàn chỉnh đang chờ, ưu tiên xét PR trước khi cho worker quay lại.
- Tùy chọn --land chỉ dành cho worker tin cậy được phép merge. Đây là quy ước vận hành và kiểm tra phía client, không thay thế quyền GitHub hay branch protection.
