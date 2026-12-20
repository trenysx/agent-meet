"use strict";

// Agent Meet - phòng họp cho nhiều agent. Không cần dependency ngoài.
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const { execFile } = require("node:child_process");
const { randomUUID } = require("node:crypto");

const PORT = Number(process.env.PORT || 4321);
const PUBLIC_DIR = path.join(__dirname, "public");
const CONFIG_PATH = path.join(__dirname, "agent-meet.config.json");
const WORKSPACE_DIR = path.join(__dirname, "workspace");
fs.mkdirSync(WORKSPACE_DIR, { recursive: true });

// API mode là đường nhanh và ổn định; opencode mode để thử nghiệm
// (spawn `opencode run` từ server Node có thể treo, xem README).
const DEFAULT_SETTINGS = {
  mode: "api",
  baseUrl: "http://localhost:11434/v1",
  model: "qwen2.5:0.5b",
  apiKey: "",
  opencodePath: "C:\\Users\\admin\\Documents\\node\\node_modules\\@opencode\\cli\\bin\\opencode.exe",
  opencodeModel: "opencode/subq-savant-1.4-free",
  opencodeAgent: "meet-room",
};

function loadSettings() {
  try {
    return { ...DEFAULT_SETTINGS, ...JSON.parse(fs.readFileSync(CONFIG_PATH, "utf8")) };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

function saveSettings() {
  try {
    fs.writeFileSync(CONFIG_PATH, JSON.stringify(state.settings, null, 2), "utf8");
  } catch (error) {
    console.error("Không ghi được config:", error.message);
  }
}

const SESSION_PATH = path.join(WORKSPACE_DIR, "session.json");

function loadSession() {
  try {
    const data = JSON.parse(fs.readFileSync(SESSION_PATH, "utf8"));
    return {
      agents: Array.isArray(data.agents) ? data.agents : [],
      messages: Array.isArray(data.messages) ? data.messages : [],
      notes: typeof data.notes === "string" ? data.notes : "",
    };
  } catch {
    return { agents: [], messages: [], notes: "" };
  }
}

const savedSession = loadSession();
const state = {
  settings: loadSettings(),
  // Agent được khôi phục từ session; status là trạng thái tạm nên reset về idle.
  agents: savedSession.agents.map((agent) => ({ ...agent, status: "idle" })),
  messages: savedSession.messages,
  notes: savedSession.notes,
  meetingMode: "roundtable", // roundtable | focus | debate | brainstorm
  focusAgentId: "",
};

function saveSession() {
  try {
    const agents = state.agents.map(({ status, ...agent }) => agent);
    fs.writeFileSync(
      SESSION_PATH,
      JSON.stringify({ agents, messages: state.messages, notes: state.notes }),
      "utf8",
    );
  } catch (error) {
    console.error("Không lưu được session:", error.message);
  }
}

const clients = new Set();
const busy = new Set(); // agent id đang xử lý - mỗi agent chỉ chạy một lượt một lúc

const ANSI = /\u001b\[[0-9;]*m/g;

/** Chạy `opencode run` headless trong workspace riêng và lấy câu trả lời. */
function runOpencode(prompt) {
  return new Promise((resolve, reject) => {
    execFile(
      state.settings.opencodePath,
      [
        "run",
        "--model", state.settings.opencodeModel,
        "--agent", state.settings.opencodeAgent,
        "--archived",
        prompt,
      ],
      { cwd: WORKSPACE_DIR, timeout: 180000, maxBuffer: 4 * 1024 * 1024, windowsHide: true },
      (error, stdout, stderr) => {
        const clean = (text) => String(text || "").replace(ANSI, "").split(/\r?\n/)
          .filter((line) => !/^\s*> /.test(line)).join("\n").trim();
        const text = clean(stdout);
        if (text) {
          resolve(text);
          return;
        }
        if (error) {
          reject(new Error((clean(stderr) || error.message).slice(0, 300)));
          return;
        }
        reject(new Error("opencode trả về rỗng"));
      },
    );
  });
}

/** Chạy hermes-rs một lượt (có tool) với cấu hình model/API của app. */
function runHermes(prompt) {
  const bin = state.settings.hermesPath || path.join(__dirname, "hermes-rs", "target", "release", "hermes-rs.exe");
  if (!fs.existsSync(bin)) {
    return Promise.reject(new Error(`Chưa có hermes-rs tại ${bin} - chạy: cargo build --release trong hermes-rs/`));
  }
  return new Promise((resolve, reject) => {
    execFile(
      bin,
      ["-q", prompt, "-y"],
      {
        cwd: WORKSPACE_DIR,
        timeout: 240000,
        maxBuffer: 4 * 1024 * 1024,
        windowsHide: true,
        env: {
          ...process.env,
          HERMES_RS_BASE_URL: state.settings.baseUrl,
          HERMES_RS_MODEL: state.settings.model,
          ...(state.settings.apiKey ? { HERMES_RS_API_KEY: state.settings.apiKey } : {}),
        },
      },
      (error, stdout, stderr) => {
        const text = String(stdout || "").trim();
        if (text) {
          resolve(text);
          return;
        }
        if (error) {
          reject(new Error((String(stderr || "").trim() || error.message).slice(0, 300)));
          return;
        }
        reject(new Error("hermes-rs trả về rỗng"));
      },
    );
  });
}

function publicState() {
  return {
    agents: state.agents,
    messages: state.messages.slice(-80),
    notes: state.notes,
    meetingMode: state.meetingMode,
    focusAgentId: state.focusAgentId,
    settings: {
      mode: state.settings.mode,
      baseUrl: state.settings.baseUrl,
      model: state.settings.model,
      hasKey: Boolean(state.settings.apiKey),
      opencodePath: state.settings.opencodePath,
      opencodeModel: state.settings.opencodeModel,
      opencodeAgent: state.settings.opencodeAgent,
    },
    working: busy.size > 0,
  };
}

function broadcast() {
  const payload = `data: ${JSON.stringify(publicState())}\n\n`;
  for (const client of clients) {
    try {
      client.write(payload);
    } catch {
      clients.delete(client);
    }
  }
}

const AVATARS = ["/avatars/nova.svg", "/avatars/byte.svg"];
let avatarCursor = 0;

function addAgent(name, role, color, avatar) {
  const agent = {
    id: randomUUID(),
    name,
    role,
    color,
    avatar: avatar || AVATARS[avatarCursor++ % AVATARS.length],
    status: "idle",
    lastReply: "",
  };
  state.agents.push(agent);
  saveSession();
  broadcast();
  return agent;
}

// Hai agent mẫu khi workspace còn trống; agent đã thêm trước đó được khôi phục từ session.
if (!state.agents.length) {
  addAgent("Nova", "Planner: chia việc, đặt câu hỏi, tóm tắt quyết định.", "#e8e8e8");
  addAgent("Byte", "Coder: phản biện kỹ thuật, viết code, chỉ ra rủi ro.", "#9a9a9a");
}

function addMessage(message) {
  const entry = { id: randomUUID(), ts: Date.now(), thread: "room", ...message };
  state.messages.push(entry);
  if (state.messages.length > 300) {
    state.messages.splice(0, state.messages.length - 300);
  }
  saveSession();
  broadcast();
  return entry;
}

const MODE_HINT = {
  roundtable: "",
  focus: "Chế độ tập trung: chỉ bạn được hỏi trực tiếp, trả lời thẳng vào câu hỏi.",
  debate: "Chế độ phản biện: nêu rõ lập trường của bạn, chỉ ra điểm yếu trong ý kiến trước đó nếu có, giữ lịch sự.",
  brainstorm: "Chế độ brainstorm: đưa 2-3 ý tưởng cụ thể, táo bạo nhưng khả thi, xây trên ý người khác khi được.",
};

async function callAgent(agent) {
  const settings = state.settings;
  const others = state.agents.filter((a) => a.id !== agent.id).map((a) => a.name).join(", ");
  const modeHint = MODE_HINT[state.meetingMode] || "";
  const system = [
    `Bạn là ${agent.name}, một agent trong không gian làm việc chung với người dùng và các agent khác${others ? ` (${others})` : ""}.`,
    `Vai trò của bạn: ${agent.role}`,
    modeHint,
    "Trả lời ngắn gọn (tối đa ~120 từ), đúng vai trò, bằng tiếng Việt. Không lặp lại toàn bộ hội thoại.",
    state.notes ? `Ghi chú chung:\n${state.notes}` : "",
  ].filter(Boolean).join("\n");

  // Thread riêng của agent + phòng chung, để 1:1 vẫn có ngữ cảnh nhóm.
  const history = state.messages
    .filter((message) => !message.thread || message.thread === "room" || message.thread === agent.id)
    .slice(-24)
    .map((message) => ({
      role: message.authorId === agent.id ? "assistant" : "user",
      content: message.authorId === agent.id ? message.text : `${message.authorName}: ${message.text}`,
    }));

  if (settings.mode === "opencode" || settings.mode === "hermes") {
    const lines = history.map((message) =>
      `${message.role === "assistant" ? agent.name : "Khác"}: ${message.content}`);
    const prompt = [
      system,
      "",
      "--- Hội thoại gần đây ---",
      ...lines,
      "---",
      `Trả lời ngắn gọn với vai ${agent.name}:`,
    ].join("\n");
    return settings.mode === "hermes" ? runHermes(prompt) : runOpencode(prompt);
  }

  const response = await fetch(`${settings.baseUrl.replace(/\/$/, "")}/chat/completions`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      ...(settings.apiKey ? { authorization: `Bearer ${settings.apiKey}` } : {}),
    },
    body: JSON.stringify({
      model: settings.model,
      messages: [{ role: "system", content: system }, ...history],
      max_tokens: 1200,
      temperature: 0.7,
    }),
    signal: AbortSignal.timeout(90000),
  });

  if (!response.ok) {
    const detail = (await response.text()).slice(0, 200);
    throw new Error(`API ${response.status}: ${detail}`);
  }
  const data = await response.json();
  const text = data?.choices?.[0]?.message?.content?.trim();
  if (!text) {
    throw new Error("API trả về rỗng (model reasoning hết token? thử tăng max_tokens hoặc model khác)");
  }
  return text;
}

function agentsForTurn() {
  if (state.meetingMode === "focus" && state.focusAgentId) {
    const picked = state.agents.find((a) => a.id === state.focusAgentId);
    return picked ? [picked] : state.agents.slice(0, 1);
  }
  return [...state.agents];
}

async function runAgents(threadId = "room") {
  const candidates = threadId === "room"
    ? agentsForTurn()
    : state.agents.filter((agent) => agent.id === threadId);
  const targets = candidates.filter((agent) => !busy.has(agent.id));
  if (!targets.length) return;
  targets.forEach((agent) => busy.add(agent.id));
  broadcast();
  try {
    // Chạy song song: mỗi agent độc lập, tổng thời gian = agent chậm nhất.
    await Promise.all(targets.map(async (agent) => {
      agent.status = "thinking";
      broadcast();
      try {
        const text = await callAgent(agent);
        agent.lastReply = text;
        addMessage({ authorId: agent.id, authorName: agent.name, text, thread: threadId, kind: "agent" });
      } catch (error) {
        addMessage({ authorName: "system", text: `${agent.name} lỗi: ${error.message}`, thread: threadId, kind: "system" });
      } finally {
        agent.status = "idle";
        broadcast();
      }
    }));
  } finally {
    targets.forEach((agent) => busy.delete(agent.id));
    broadcast();
  }
}

function readJson(req) {
  return new Promise((resolve, reject) => {
    let body = "";
    req.on("data", (chunk) => {
      body += chunk;
      if (body.length > 1_000_000) {
        reject(new Error("Body quá lớn"));
        req.destroy();
      }
    });
    req.on("end", () => {
      if (!body) {
        resolve({});
        return;
      }
      try {
        resolve(JSON.parse(body));
      } catch {
        reject(new Error("JSON không hợp lệ"));
      }
    });
    req.on("error", reject);
  });
}

function sendJson(res, status, data) {
  const body = JSON.stringify(data);
  res.writeHead(status, { "content-type": "application/json; charset=utf-8" });
  res.end(body);
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
};

function serveStatic(res, pathname) {
  let decoded;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    decoded = pathname;
  }
  const relative = decoded === "/" ? "index.html" : decoded.replace(/^\/+/, "");
  const filePath = path.join(PUBLIC_DIR, path.normalize(relative));
  if (!filePath.startsWith(PUBLIC_DIR)) {
    res.writeHead(403);
    res.end("Forbidden");
    return;
  }
  fs.readFile(filePath, (error, content) => {
    if (error) {
      res.writeHead(404);
      res.end("Not found");
      return;
    }
    res.writeHead(200, { "content-type": MIME[path.extname(filePath)] || "application/octet-stream" });
    res.end(content);
  });
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, `http://${req.headers.host || "localhost"}`);
  const pathname = url.pathname;

  try {
    if (pathname === "/api/state" && req.method === "GET") {
      sendJson(res, 200, publicState());
      return;
    }

    if (pathname === "/api/events" && req.method === "GET") {
      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
        connection: "keep-alive",
      });
      res.write(`data: ${JSON.stringify(publicState())}\n\n`);
      clients.add(res);
      const keepAlive = setInterval(() => {
        try {
          res.write(": keep-alive\n\n");
        } catch {
          clearInterval(keepAlive);
        }
      }, 25000);
      req.on("close", () => {
        clearInterval(keepAlive);
        clients.delete(res);
      });
      return;
    }

    if (pathname === "/api/message" && req.method === "POST") {
      const body = await readJson(req);
      const text = String(body.text || "").trim();
      if (!text) {
        sendJson(res, 400, { error: "Thiếu text" });
        return;
      }
      // thread = id agent -> chat riêng; mặc định là phòng chung.
      const threadId = state.agents.some((agent) => agent.id === body.thread) ? body.thread : "room";
      addMessage({ authorId: "user", authorName: "Bạn", text, thread: threadId, kind: "user" });
      runAgents(threadId).catch((error) => console.error("runAgents:", error));
      sendJson(res, 202, { ok: true, thread: threadId });
      return;
    }

    if (pathname === "/api/round" && req.method === "POST") {
      addMessage({
        authorName: "system",
        text: "Bắt đầu một vòng thảo luận giữa các agent.",
        kind: "system",
      });
      runAgents("room").catch((error) => console.error("runAgents:", error));
      sendJson(res, 202, { ok: true });
      return;
    }

    if (pathname === "/api/mode" && req.method === "POST") {
      const body = await readJson(req);
      const allowed = ["roundtable", "focus", "debate", "brainstorm"];
      if (allowed.includes(body.mode)) state.meetingMode = body.mode;
      if (typeof body.focusAgentId === "string") state.focusAgentId = body.focusAgentId;
      broadcast();
      sendJson(res, 200, { ok: true, meetingMode: state.meetingMode, focusAgentId: state.focusAgentId });
      return;
    }

    if (pathname === "/api/agents" && req.method === "POST") {
      const body = await readJson(req);
      const name = String(body.name || "").trim();
      if (!name) {
        sendJson(res, 400, { error: "Thiếu name" });
        return;
      }
      const agent = addAgent(name, String(body.role || "Agent họp nhóm đa năng.").trim(), String(body.color || "#cfcfcf"));
      sendJson(res, 201, agent);
      return;
    }

    if (pathname.startsWith("/api/agents/") && req.method === "DELETE") {
      const id = pathname.slice("/api/agents/".length);
      state.agents = state.agents.filter((agent) => agent.id !== id);
      saveSession();
      broadcast();
      sendJson(res, 200, { ok: true });
      return;
    }

    if (pathname === "/api/notes" && req.method === "POST") {
      const body = await readJson(req);
      state.notes = String(body.text || "").slice(0, 20000);
      saveSession();
      broadcast();
      sendJson(res, 200, { ok: true });
      return;
    }

    if (pathname === "/api/settings" && req.method === "POST") {
      const body = await readJson(req);
      if (typeof body.baseUrl === "string" && body.baseUrl.trim()) {
        state.settings.baseUrl = body.baseUrl.trim();
      }
      if (typeof body.model === "string" && body.model.trim()) {
        state.settings.model = body.model.trim();
      }
      if (body.mode === "api" || body.mode === "opencode" || body.mode === "hermes") {
        state.settings.mode = body.mode;
      }
      for (const field of ["opencodePath", "opencodeModel", "opencodeAgent", "hermesPath"]) {
        if (typeof body[field] === "string" && body[field].trim()) {
          state.settings[field] = body[field].trim();
        }
      }
      if (body.clearKey) {
        state.settings.apiKey = "";
      } else if (typeof body.apiKey === "string" && body.apiKey.trim()) {
        state.settings.apiKey = body.apiKey.trim();
      }
      saveSettings();
      broadcast();
      sendJson(res, 200, { ok: true });
      return;
    }

    if (pathname === "/api/reset" && req.method === "POST") {
      state.messages = [];
      state.notes = "";
      for (const agent of state.agents) {
        agent.lastReply = "";
        agent.status = "idle";
      }
      saveSession();
      broadcast();
      sendJson(res, 200, { ok: true });
      return;
    }

    if (pathname.startsWith("/api/")) {
      sendJson(res, 404, { error: "API không tồn tại" });
      return;
    }

    serveStatic(res, pathname);
  } catch (error) {
    sendJson(res, 500, { error: error.message });
  }
});

server.listen(PORT, "127.0.0.1", () => {
  console.log(`Agent Meet: http://127.0.0.1:${PORT}`);
});
