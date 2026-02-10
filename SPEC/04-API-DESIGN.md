# API/协议设计 (API-DESIGN)

> 项目：g - AI API Gateway
> 版本：1.0.0
> 最后更新：2025-02-10

---

## API-GATEWAY-001: 网关代理接口

**关联需求**: REQ-GATEWAY-002, REQ-GATEWAY-003, REQ-GATEWAY-004, REQ-GATEWAY-005

**关联设计**: ARCH-GATEWAY-001, DATA-GATEWAY-001

**状态**: ✅ 已实现 [commit: 9ec8193]

---

### 设计原则

网关采用**路径透传**设计，保留客户端原始请求路径，不做路径重写。

这意味着：
- 客户端使用 OpenAI SDK 调用 `/v1/chat/completions`
- 网关接收后将请求转发到配置的目标端点
- 转发时保持原始路径（或根据目标协议调整）

---

### 支持的端点路径

网关支持所有 llm-converter 定义的协议路径：

| 路径 | 方法 | Category | 说明 |
|------|------|----------|------|
| `/v1/chat/completions` | POST | Chat | OpenAI 聊天完成 |
| `/v1/messages` | POST | Chat | Anthropic 消息 |
| `/v1/embeddings` | POST | Embeddings | 文本嵌入 |
| `/v1/rerank` | POST | Rerank | 文本重排序 |
| `/v1/images/generations` | POST | Image | 图像生成 |
| `/v1/audio/*` | POST | Audio | 音频处理 |
| `/v1/realtime` | WS | Realtime | 实时对话（可选） |

**路径检测**: 使用 llm-converter 的 `protocol_routes::find_route()` 函数

---

### 请求处理

#### 请求解析

| 字段来源 | 字段名 | 说明 |
|----------|--------|------|
| 请求体 JSON | `model` | 模型名称（用于路由匹配） |
| URL 参数 | `model` | 备用模型名称来源 |

#### Header 处理

| Header | 处理方式 | 说明 |
|--------|----------|------|
| `Authorization` | 转发 | 转发到目标供应商 |
| `Content-Type` | 转发 | 保留原始内容类型 |
| `User-Agent` | 重写 | 替换为网关标识 |
| `Host` | 重写 | 替换为目标端点 Host |
| `X-Request-ID` | 生成/转发 | 请求追踪 ID |

---

### 响应处理

#### 成功响应

| 状态码 | 说明 |
|--------|------|
| 200 | 请求成功（非流式） |
| 201 | 资源创建成功 |

响应体格式由目标供应商协议决定，网关不做修改（除非需要协议转换）。

#### 错误响应

统一错误格式（见 DATA-GATEWAY-002）：

```json
{
  "error": {
    "code": "ERROR_CODE",
    "message": "Human readable error message",
    "type": "error_type",
    "details": {}
  },
  "request_id": "req_xxx"
}
```

---

### 流式响应

#### 流式检测

| 检测条件 | 说明 |
|----------|------|
| 请求体 `stream: true` | 标识流式请求 |
| 请求体 `stream: "true"` | 兼容字符串值 |

#### 流式处理流程

```
客户端 (请求 stream=true)
    │
    ▼
┌─────────────────────────────────────────────────────────────┐
│  网关处理流程                                                │
│                                                             │
│  1. 检测到 stream=true                                       │
│  2. 设置响应 Header:                                         │
│     - Content-Type: text/event-stream                       │
│     - Cache-Control: no-cache                               │
│     - Connection: keep-alive                                │
│  3. 连接到目标端点                                           │
│  4. 读取 SSE 数据块                                          │
│  5. 逐块转换（如需要协议转换）                               │
│  6. 立即转发给客户端                                         │
│  7. 处理客户端断开连接                                       │
└─────────────────────────────────────────────────────────────┘
    │
    ▼
SSE 流式响应
```

---

### 协议转换规则

#### 转换决策

| 条件 | 操作 |
|------|------|
| 客户端协议 = 目标协议 | 直接转发，不转换 |
| 客户端协议 ≠ 目标协议 | 使用 llm-converter 转换 |

#### 转换限制

| 限制 | 说明 |
|------|------|
| 类别限制 | 只允许同类别转换（Chat → Chat） |
| 字段映射 | 目标协议不支持的字段将被丢弃 |
| 流式转换 | 使用 llm-converter 流式转换 API |

---

### 健康检查端点

| 路径 | 方法 | 响应 |
|------|------|------|
| `/health` | GET | `{"status":"ok"}` |
| `/ping` | GET | `"pong"` |

---

### 请求示例

#### 示例 1: OpenAI 格式请求，转发到 Anthropic

**客户端请求**:

```bash
curl http://localhost:8080/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "claude-3-opus-20240229",
    "messages": [{"role": "user", "content": "Hello!"}]
  }'
```

**网关处理**:
1. 检测路径 `/v1/chat/completions` → Category: Chat
2. 提取模型 `claude-3-opus-20240229`
3. 匹配配置 `pattern: "claude-*"` → 目标 Anthropic
4. 转换 OpenAI 格式 → Anthropic 格式
5. 发送到 Anthropic API
6. 转换 Anthropic 响应 → OpenAI 格式
7. 返回给客户端

**客户端响应** (OpenAI 格式):

```json
{
  "id": "chatcmpl-xxx",
  "object": "chat.completion",
  "created": 1234567890,
  "model": "claude-3-opus-20240229",
  "choices": [{
    "index": 0,
    "message": {
      "role": "assistant",
      "content": "Hello! How can I help you today?"
    },
    "finish_reason": "stop"
  }],
  "usage": {
    "prompt_tokens": 10,
    "completion_tokens": 20,
    "total_tokens": 30
  }
}
```

#### 示例 2: 流式请求

**客户端请求**:

```bash
curl http://localhost:8080/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4",
    "messages": [{"role": "user", "content": "Count to 10"}],
    "stream": true
  }'
```

**网关响应** (SSE 流):

```
data: {"id":"chatcmpl-xxx","object":"chat.completion.chunk","created":1234567890,"model":"gpt-4","choices":[{"index":0,"delta":{"content":"1"},"finish_reason":null}]}

data: {"id":"chatcmpl-xxx","object":"chat.completion.chunk","created":1234567890,"model":"gpt-4","choices":[{"index":0,"delta":{"content":", "},"finish_reason":null}]}

...

data: [DONE]
```

---

### 配置示例对应的协议映射

| 模型模式 | 目标供应商 | 目标协议 | 转换需求 |
|----------|-----------|----------|----------|
| `gpt-*` | OpenAI | `openai_chat` | 无（默认） |
| `claude-*` | Anthropic | `anthropic_messages` | OpenAI ↔ Anthropic |
| `gemini-*` | Google | `gemini_chat` | OpenAI ↔ Gemini |
| `llama*` | Ollama | `ollama_chat` | OpenAI ↔ Ollama |
