// hermes-rs - bản Rust tối giản của Hermes Agent.
// Provider-agnostic (OpenAI-compatible), session bền trên đĩa, memory dài hạn, tool calling.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---------------- Config ----------------

#[derive(Serialize, Deserialize, Clone, Default)]
struct ConfigFile {
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    temperature: Option<f64>,
}

#[derive(Clone)]
struct Config {
    base_url: String,
    model: String,
    api_key: String,
    temperature: f64,
}

struct Args {
    prompt: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    resume: Option<String>,
    cont: bool,
    yes: bool,
    tools: bool,
    help: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            prompt: None,
            model: None,
            base_url: None,
            api_key: None,
            resume: None,
            cont: false,
            yes: false,
            tools: true,
            help: false,
        }
    }
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut next = |what: &str| it.next().ok_or(format!("Thiếu giá trị sau {what}"));
        match arg.as_str() {
            "chat" => {}
            "-q" | "--query" => args.prompt = Some(next("-q")?),
            "--model" => args.model = Some(next("--model")?),
            "--base-url" => args.base_url = Some(next("--base-url")?),
            "--api-key" => args.api_key = Some(next("--api-key")?),
            "-c" | "--continue" => args.cont = true,
            "--resume" => args.resume = Some(next("--resume")?),
            "-y" | "--yes" => args.yes = true,
            "--no-tools" => args.tools = false,
            "-h" | "--help" => args.help = true,
            other => return Err(format!("Tham số lạ: {other}")),
        }
    }
    Ok(args)
}

fn hermes_home() -> PathBuf {
    if let Ok(home) = std::env::var("HERMES_HOME") {
        return PathBuf::from(home);
    }
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join(".hermes-rs")
}

fn resolve_config(args: &Args) -> Result<Config, String> {
    let file: ConfigFile = fs::read_to_string(hermes_home().join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let env = |key: &str| std::env::var(key).ok();
    let base_url = args
        .base_url
        .clone()
        .or_else(|| env("HERMES_RS_BASE_URL"))
        .or(file.base_url)
        .unwrap_or_else(|| "http://localhost:11434/v1".into());
    let model = args
        .model
        .clone()
        .or_else(|| env("HERMES_RS_MODEL"))
        .or(file.model)
        .unwrap_or_else(|| "qwen2.5:0.5b".into());
    let api_key = args
        .api_key
        .clone()
        .or_else(|| env("HERMES_RS_API_KEY"))
        .or_else(|| env("OPENAI_API_KEY"))
        .or(file.api_key)
        .unwrap_or_default();
    Ok(Config {
        base_url: base_url.trim_end_matches('/').to_string(),
        model,
        api_key,
        temperature: file.temperature.unwrap_or(0.7),
    })
}

// ---------------- Session ----------------

#[derive(Serialize, Deserialize)]
struct Session {
    id: String,
    updated: u64,
    messages: Vec<Value>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sessions_dir() -> PathBuf {
    hermes_home().join("sessions")
}

fn new_session() -> Session {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    Session {
        id: format!("{}-{:03}", now_secs(), nanos % 1000),
        updated: now_secs(),
        messages: Vec::new(),
    }
}

fn latest_session() -> Result<Session, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(sessions_dir())
        .map_err(|e| format!("Chưa có session nào: {e}"))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|ext| ext == "json").unwrap_or(false))
        .collect();
    files.sort();
    let path = files.pop().ok_or("Chưa có session nào để tiếp tục")?;
    read_session(&path)
}

fn read_session(path: &PathBuf) -> Result<Session, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Không đọc được session: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("Session hỏng: {e}"))
}

fn load_session(args: &Args) -> Result<Session, String> {
    if let Some(id) = &args.resume {
        return read_session(&sessions_dir().join(format!("{id}.json")));
    }
    if args.cont {
        return latest_session();
    }
    Ok(new_session())
}

fn save_session(session: &mut Session) -> Result<(), String> {
    session.updated = now_secs();
    fs::create_dir_all(sessions_dir()).map_err(|e| format!("Không tạo được thư mục session: {e}"))?;
    let path = sessions_dir().join(format!("{}.json", session.id));
    let raw = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| format!("Không ghi được session: {e}"))
}

// ---------------- Memory ----------------

fn memory_path() -> PathBuf {
    hermes_home().join("MEMORY.md")
}

fn load_memory() -> String {
    fs::read_to_string(memory_path()).unwrap_or_default()
}

fn append_memory(text: &str) -> Result<(), String> {
    fs::create_dir_all(hermes_home()).map_err(|e| e.to_string())?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(memory_path())
        .map_err(|e| format!("Không mở được MEMORY.md: {e}"))?;
    writeln!(file, "- {text}").map_err(|e| format!("Không ghi được MEMORY.md: {e}"))
}

// ---------------- LLM ----------------

fn chat_completion(cfg: &Config, body: &Value) -> Result<Value, String> {
    let url = format!("{}/chat/completions", cfg.base_url);
    let mut request = ureq::post(&url)
        .timeout(Duration::from_secs(180))
        .set("Content-Type", "application/json");
    if !cfg.api_key.is_empty() {
        request = request.set("Authorization", &format!("Bearer {}", cfg.api_key));
    }
    match request.send_json(body.clone()) {
        Ok(response) => response
            .into_json::<Value>()
            .map_err(|e| format!("JSON trả về hỏng: {e}")),
        Err(ureq::Error::Status(code, response)) => {
            let detail = response.into_string().unwrap_or_default();
            Err(format!("API {code}: {}", detail.chars().take(300).collect::<String>()))
        }
        Err(err) => Err(format!("Không gọi được API: {err}")),
    }
}

fn system_prompt(memory: &str) -> String {
    let mut prompt = String::from(
        "Bạn là hermes-rs, một agent tự động chạy trên máy người dùng. Trả lời ngắn gọn, thực dụng. \
         Khi cần dữ kiện thật (file, lệnh) thì dùng tool thay vì đoán.",
    );
    if !memory.trim().is_empty() {
        prompt.push_str("\n\nBộ nhớ dài hạn (ưu tiên làm theo):\n");
        prompt.push_str(memory.trim());
    }
    prompt
}

fn build_messages(session: &Session, memory: &str) -> Vec<Value> {
    let mut messages = vec![json!({ "role": "system", "content": system_prompt(memory) })];
    messages.extend(session.messages.iter().cloned());
    messages
}

fn tool_defs() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "shell",
                "description": "Chạy một lệnh shell trên máy (cmd trên Windows, sh trên Unix) và trả về output.",
                "parameters": {
                    "type": "object",
                    "properties": { "command": { "type": "string", "description": "Lệnh cần chạy" } },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Đọc nội dung một file text.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string", "description": "Đường dẫn file" } },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Ghi nội dung vào file (tạo mới hoặc ghi đè).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Đường dẫn file" },
                        "content": { "type": "string", "description": "Nội dung cần ghi" }
                    },
                    "required": ["path", "content"]
                }
            }
        }
    ])
}

// ---------------- Tools ----------------

fn confirm(question: &str) -> bool {
    print!("{question} [y/N] ");
    io::stdout().flush().ok();
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).ok();
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes" | "có" | "co")
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}\n[... còn nữa, đã cắt bớt]")
}

fn run_tool(call: &Value, approval: Approval) -> String {
    let name = call["function"]["name"].as_str().unwrap_or("");
    let raw_args = call["function"]["arguments"].as_str().unwrap_or("{}");
    let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
    let preview = truncate(raw_args, 200);
    let allowed = match approval {
        Approval::Auto => true,
        Approval::Ask => confirm(&format!("Chạy tool {name} {preview}?")),
        Approval::Deny => false,
    };
    if !allowed {
        return "Người dùng chưa cho phép chạy tool này (dùng -y để tự đồng ý).".into();
    }
    let result = match name {
        "shell" => match args["command"].as_str() {
            Some(command) => {
                let output = if cfg!(windows) {
                    Command::new("cmd").args(["/C", command]).output()
                } else {
                    Command::new("sh").args(["-c", command]).output()
                };
                match output {
                    Ok(out) => {
                        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
                        text.push_str(&String::from_utf8_lossy(&out.stderr));
                        if text.trim().is_empty() {
                            format!("(không có output, exit code {:?})", out.status.code())
                        } else {
                            truncate(&text, 4000)
                        }
                    }
                    Err(err) => format!("Lỗi chạy lệnh: {err}"),
                }
            }
            None => "Thiếu tham số command".into(),
        },
        "read_file" => match args["path"].as_str() {
            Some(path) => match fs::read_to_string(path) {
                Ok(text) => truncate(&text, 8000),
                Err(err) => format!("Không đọc được file: {err}"),
            },
            None => "Thiếu tham số path".into(),
        },
        "write_file" => match (args["path"].as_str(), args["content"].as_str()) {
            (Some(path), Some(content)) => match fs::write(path, content) {
                Ok(()) => format!("Đã ghi {path}"),
                Err(err) => format!("Không ghi được file: {err}"),
            },
            _ => "Thiếu tham số path/content".into(),
        },
        other => format!("Tool không tồn tại: {other}"),
    };
    result
}

#[derive(Clone, Copy)]
enum Approval {
    Auto,
    Ask,
    Deny,
}

// ---------------- Agent loop ----------------

fn run_turn(
    cfg: &Config,
    session: &mut Session,
    memory: &str,
    prompt: &str,
    approval: Approval,
    tools_on: bool,
) -> Result<(), String> {
    session
        .messages
        .push(json!({ "role": "user", "content": prompt }));
    for _ in 0..8 {
        let mut body = json!({
            "model": cfg.model,
            "messages": build_messages(session, memory),
            "temperature": cfg.temperature,
        });
        if tools_on {
            body["tools"] = tool_defs();
        }
        let data = chat_completion(cfg, &body)?;
        let message = data["choices"][0]["message"].clone();
        let text = message["content"].as_str().unwrap_or("").trim().to_string();
        let tool_calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        session.messages.push(message);
        if !tool_calls.is_empty() {
            for call in tool_calls {
                let output = run_tool(&call, approval);
                session.messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call["id"],
                    "content": output,
                }));
            }
            save_session(session)?;
            continue;
        }
        if !text.is_empty() {
            println!("{text}");
        }
        save_session(session)?;
        return Ok(());
    }
    Err("Vượt quá 8 lượt gọi tool - dừng để tránh lặp vô hạn".into())
}

fn repl(
    cfg: &Config,
    session: &mut Session,
    memory: &mut String,
    approval: Approval,
    tools_on: bool,
) -> Result<(), String> {
    println!(
        "hermes-rs - session {}. Gõ /exit để thoát, /memory <text> để ghi nhớ.",
        session.id
    );
    loop {
        print!("❯ ");
        io::stdout().flush().ok();
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }
        if matches!(input, "/exit" | "exit" | "quit") {
            break;
        }
        if let Some(text) = input.strip_prefix("/memory ") {
            append_memory(text)?;
            memory.push_str("\n- ");
            memory.push_str(text);
            println!("Đã lưu vào bộ nhớ dài hạn.");
            continue;
        }
        if let Err(err) = run_turn(cfg, session, memory, input, approval, tools_on) {
            eprintln!("Lỗi: {err}");
        }
    }
    Ok(())
}

// ---------------- Main ----------------

fn usage() {
    println!(
        "hermes-rs - agent CLI tối giản (bản Rust của Hermes)\n\
         \n\
         Dùng:\n\
           hermes-rs                       chế độ chat tương tác\n\
           hermes-rs -q \"câu hỏi\"          hỏi một lần rồi thoát\n\
           hermes-rs -c                    tiếp tục session gần nhất\n\
           hermes-rs --resume <id>          mở lại session cụ thể\n\
         \n\
         Tùy chọn:\n\
           --model <tên>       model (mặc định $HERMES_RS_MODEL hoặc qwen2.5:0.5b)\n\
           --base-url <url>    OpenAI-compatible endpoint (mặc định localhost:11434/v1)\n\
           --api-key <key>     API key (hoặc $HERMES_RS_API_KEY)\n\
           -y, --yes           tự đồng ý chạy tool (mặc định hỏi từng lần)\n\
           --no-tools          tắt tool calling\n\
         \n\
         Cấu hình lưu ở ~/.hermes-rs/config.json, session ở ~/.hermes-rs/sessions/, \
         bộ nhớ ở ~/.hermes-rs/MEMORY.md"
    );
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    if args.help {
        usage();
        return Ok(());
    }
    let cfg = resolve_config(&args)?;
    let mut session = load_session(&args)?;
    let mut memory = load_memory();

    let interactive = args.prompt.is_none();
    let approval = if !args.tools {
        Approval::Deny
    } else if args.yes {
        Approval::Auto
    } else if interactive {
        Approval::Ask
    } else {
        // Chạy một lần (-q) mà không có -y: không hỏi được, nên từ chối tool.
        Approval::Deny
    };

    if let Some(prompt) = args.prompt {
        run_turn(&cfg, &mut session, &memory, &prompt, approval, args.tools)
    } else {
        repl(&cfg, &mut session, &mut memory, approval, args.tools)
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("hermes-rs: {err}");
        std::process::exit(1);
    }
}
