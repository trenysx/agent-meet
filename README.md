# Agent Meet

Phòng họp kiểu Google Meet cho nhiều agent AI: bạn nói chuyện bằng chữ hoặc **mic**, mỗi agent có một "camera" (khung hiển thị câu trả lời), và cả phòng chia sẻ ghi chú chung.

## Chạy

```powershell
cd agent-meet
node server.js
# mở http://127.0.0.1:4321
```

Không cần cài dependency. Cần Node 18+ (đã test với Node 26).

## Cấu hình AI

Bấm **⚙ Cài đặt** trong app:

- **Preset nhanh**: NVIDIA NIM, OpenAI, OpenRouter, Ollama local - tự điền base URL
- **API base URL**: endpoint OpenAI-compatible, ví dụ `https://integrate.api.nvidia.com/v1` (NVIDIA), `http://localhost:11434/v1` (Ollama), `https://api.openai.com/v1`
- **Model**: tên model, ví dụ `meta/llama-3.1-8b-instruct` (NVIDIA), `qwen2.5:0.5b`, `gpt-4o-mini`
- **API key**: dán key NVIDIA (`nvapi-...`), OpenAI (`sk-...`)...

Engine **opencode** (spawn `opencode run` mỗi lượt) vẫn chọn được nhưng đang **thử nghiệm**: chạy từ server Node có thể treo tới timeout, nên mặc định dùng API mode.

Cấu hình lưu ở `agent-meet.config.json` (không commit - xem `.gitignore`).

## Tính năng

- Nhiều agent trong một phòng, mỗi agent có vai trò (system prompt) riêng
- Gửi tin nhắn → tất cả agent trả lời lần lượt, có ngữ cảnh của nhau
- **Mic** 🎤: nhận giọng nói tiếng Việt bằng Web Speech API (Chrome/Edge; cần quyền mic)
- **Loa** 🔊: đọc câu trả lời bằng TTS của hệ điều hành
- **Camera** 📷 mỗi agent: bật/tắt khung output; **tắt tiếng** riêng từng agent
- **Vòng thảo luận** 🔁: các agent tự nói với nhau một vòng
- **Ghi chú chung** 📝: ngữ cảnh dùng chung cho mọi agent
- Thêm/mời ra agent, xóa phòng

## Giới hạn (thật thà)

- Agent là AI văn bản - "camera" là khung hiển thị câu trả lời, không phải video thật.
- Mic dùng Web Speech API: chỉ Chrome/Edge trên desktop, cần cho phép quyền mic; nhận dạng tiếng Việt phụ thuộc trình duyệt.
- TTS phụ thuộc giọng có sẵn trong Windows.
- Server chỉ nghe ở `127.0.0.1` (máy local), không mở ra mạng ngoài.
- Agent chưa chạy được lệnh trên máy - bản này là chat/họp, không phải executor.

## App desktop

Cửa sổ desktop (Tauri v2) tự bật server Node khi mở và tắt server khi đóng:

```powershell
cd desktop\src-tauri
cargo build --release
.\target\release\agent-meet-desktop.exe
```

Mặc định tìm server ở `C:\Users\admin\Documents\Default Project\agent-meet`
(đổi bằng biến môi trường `AGENT_MEET_HOME`). Cần Node trong PATH.

## Cấu trúc

```
agent-meet/
├── server.js        # HTTP + SSE + gọi API AI, không dependency
├── public/
│   └── index.html   # toàn bộ UI (CSS + JS inline)
└── desktop/
    └── src-tauri/   # vỏ desktop Tauri v2 (tự bật/tắt server)
```
