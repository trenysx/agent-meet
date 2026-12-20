# hermes-rs

Bản Rust tối giản của [Hermes Agent](https://github.com/NousResearch/hermes-agent) (MIT), nằm trong repo Agent Meet.

## Đã có (MVP lõi)

- **Provider-agnostic**: mọi endpoint OpenAI-compatible (NVIDIA, OpenRouter, Ollama, DeepSeek...)
- **Session bền**: mỗi lượt chat lưu JSON trong `~/.hermes-rs/sessions/`, `-c` để tiếp tục, `--resume <id>` để mở lại
- **Memory dài hạn**: `~/.hermes-rs/MEMORY.md` được nạp vào system prompt mỗi lượt; gõ `/memory <text>` trong chat để ghi nhớ
- **Tool calling**: `shell`, `read_file`, `write_file` với cơ chế xin phép (`-y` để tự đồng ý, mặc định hỏi từng lần)
- **Chat tương tác** hoặc hỏi một lần (`-q`)

## Cấu hình

`~/.hermes-rs/config.json`:

```json
{ "base_url": "https://integrate.api.nvidia.com/v1", "model": "qwen/qwen4-35b-a3b", "api_key": "..." }
```

Hoặc env: `HERMES_RS_BASE_URL`, `HERMES_RS_MODEL`, `HERMES_RS_API_KEY` (fallback `OPENAI_API_KEY`).

## Build & chạy

```powershell
cargo build --release
.\target\release\hermes-rs.exe --help
```

## Chưa có (so với Hermes đầy đủ - làm dần)

Messaging gateway (Discord/Telegram...), skills tự học, profiles, MCP, memory backend đa dạng, desktop/TUI riêng, subagent delegation, cron.
