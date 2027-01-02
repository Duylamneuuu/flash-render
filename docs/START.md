# FLASH trên Devin Cloud

Bốn phiên A, B, C, D ngang quyền dùng Ubuntu mặc định và Free. Mỗi phiên có bản clone đầy đủ riêng. Git trên origin/main lưu trạng thái chung. Không có phiên điều phối và không cần lịch tạo phiên mới.

## Bắt đầu và tiếp tục

1. Xác nhận Free trong phiên, chi phí on-demand bằng 0 và quyền GitHub hiện có. Không dùng model dự phòng, GPU trả phí, PAT mới hoặc phiên con.
2. Mỗi phiên dùng tối đa một self-reminder qua devin_reminder_manage gửi về đúng phiên đó. Kiểm tra lịch sẵn có trước khi đặt, dùng chu kỳ hai giờ so le giữa các phiên và giới hạn UNTIL trước 2027-01-29 23:59:59 giờ Việt Nam. Nếu không thể giữ Free, dừng và báo chủ repo.
3. Mỗi lượt làm tối đa ba card hoặc hai giờ. Trước mỗi card, fetch main, kiểm tra PAUSE, hold, quyền truy cập, việc dở và PR đang mở. Đọc [quy tắc worker](../AGENTS.md), [hợp đồng](CONTRACTS.md) và plan/tasks.txt. Chạy `python3 scripts/worker.py status` rồi `python3 scripts/worker.py claim`. Nếu IDLE thì kết thúc lượt. Không chờ bằng vòng lặp.
4. Mỗi phiên chỉ được tự squash-merge PR hẹp của chính mình theo AGENTS.md khi chủ repo cho phép. Kiểm tra cả nội dung Devin Review trên đúng commit, các thảo luận, FLASH CI và yêu cầu review của GitHub. Nếu main tiến lên, đồng bộ và kiểm thử lại. Không tự duyệt thay người khác.
5. Kết thúc lượt với danh sách card, PR, SHA, test, vấn đề và thời điểm nhắc tiếp theo. Không tạo lịch chồng. Hủy lời nhắc của mình nếu hoàn tất toàn bộ, gặp PAUSE, hết hạn, mất Free, mất quyền hoặc lỗi hạ tầng lặp lại. Khi thay phiên đã hết tuổi thọ, kiểm tra lịch cũ và số slot Free trước.



- Xem [90 issue](https://github.com/Duylamneuuu/flash-render/issues), [PR](https://github.com/Duylamneuuu/flash-render/pulls), [CI](https://github.com/Duylamneuuu/flash-render/actions) và trạng thái hàng đợi từ lệnh status. Chỉ đóng issue chưa đủ để mở việc phụ thuộc.
- Tạm dừng bằng cách thêm file .flash/PAUSE trên main và tắt lịch Devin. Để giữ riêng một việc, thêm .flash/hold/1-canvas chẳng hạn. Xóa file tương ứng để mở lại. Các file này không hủy tiến trình đang chạy.
- Phiên mất kết nối để lại nhánh cũ. Sau 3 giờ kể từ commit gần nhất, nhánh được đánh dấu recover. Một worker mới nhận tiếp bằng cùng lệnh claim. Code chưa push không thể khôi phục qua GitHub.
- Công việc blocked cần chủ repo xử lý. Khi đầu nhánh không còn commit [blocked], worker có thể tiếp tục sau thời gian chờ. Không xóa nhánh chưa merge. Nếu có PR hoàn chỉnh đang chờ, ưu tiên xét PR trước khi cho worker quay lại.
- Tùy chọn --land chỉ dành cho worker tin cậy được phép merge. Đây là quy ước vận hành và kiểm tra phía client, không thay thế quyền GitHub hay branch protection.
## FLASH Worker cloud

When native review is absent, trusted main also accepts a fresh Ed25519 PASS
from the independent reviewer via the configured relay on a scoped App PR.
The relay posts a COMMENT on the current commit. The signal just requests
another check. Both SHAs, signature, CI, review state and scope are verified
by the cloud workflow. A BLOCK requires a new head and independent review.
Workers read signed feedback with review_inbox.py on their own wake.
Do not reuse a receipt after syncing main. No worker needs the App private key.

For a card explicitly assigned to the cloud PR path, finish and push via worker.py, then submit the official issue number, card and exact head to the owner. Do not use ship.py on that path. The owner can dispatch from main with:

    gh workflow run flash-cloud.yml --ref main -f card=2-canvas -f issue=16 -f head=<full-sha>

The App opens the PR only after checking main, scope, marker and issue. FLASH CI completion triggers review checks on App PRs only. A missing or old bot review, unresolved discussion, failed check, paused queue, stale base or unknown state leaves the PR open. Inspect the workflow summary and fix on the same branch. For a late review, re-dispatch on the same head. Never send keys to sessions or use a paid fallback.

For owner-authenticated CLI workers the normal finish push on an existing flash branch signals the App automatically. Wait for FLASH submit and FLASH Worker cloud. Use owner dispatch only for recovery. Do not create duplicate PRs. The unprivileged signal carries no token or artifact. Only the trusted main workflow receives App credentials.

For App-created PRs only, if Devin Review is absent, the owner may record an independent Free reviewer result and Codex verification using an APPROVED GitHub review on the exact head. First line must be “FLASH independent review” followed by a colon, space and the full SHA. Include review evidence. Workers may never submit this approval. A submitted owner approval or Devin review on the current head now signals a fresh check from trusted main. This signal has no permissions and cannot authorize a merge. If main advanced, sync the branch and repeat validation and review on the new SHA. Owner dispatch remains available for recovery. Never override a bot finding or a change request.
