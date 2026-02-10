# 数据结构 (DATA-STRUCTURE)

> 项目：g - AI API Gateway
> 版本：1.0.0
> 最后更新：2025-02-10

---

## DATA-GATEWAY-001: 模型路由配置

**关联需求**: REQ-GATEWAY-001

**关联设计**: ARCH-GATEWAY-001

**状态**: ✅ 已实现 [commit: d9408a4]

---

### 配置文件结构

**文件位置**: `~/.g/config.yaml` 或通过环境变量 `G_CONFIG_PATH` 指定

**格式**: YAML

### 顶层结构

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| models | array | 是 | - | 模型路由配置数组 |
| gateway | object | 否 | 见下表 | 网关运行配置 |
| default | object | 否 | - | 默认端点配置（模型未匹配时使用） |

### models 数组项

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| pattern | string | 是 | - | 模型名称模式，支持 `*` 前缀匹配 |
| vendor | string | 是 | - | 供应商标识（用于日志） |
| base_url | string | 是 | - | 目标 API 端点 URL |
| protocol | string | 是 | - | 目标协议类型（llm-converter Protocol 枚举值） |
| api_key | string | 否* | - | API Key（直接配置，推荐） |
| api_key_env | string | 否* | - | API Key 环境变量名（备选） |
| model_name | string | 否 | - | 上游实际使用的模型名（映射后） |

*注：`api_key` 和 `api_key_env` 至少需配置一个

**pattern 匹配规则**:

| 模式 | 匹配示例 | 说明 |
|------|----------|------|
| `gpt-4` | `gpt-4` | 精确匹配 |
| `gpt-*` | `gpt-4`, `gpt-3.5-turbo` | 前缀匹配 |
| `claude-*` | `claude-3-opus`, `claude-3-sonnet` | 前缀匹配 |
| `*` | 所有模型 | 全局匹配（应放在最后） |

### gateway 配置

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| listen_addr | string | 否 | `0.0.0.0:8080` | 网关监听地址 |
| log_level | string | 否 | `info` | 日志级别：debug, info, warn, error |
| log_format | string | 否 | `pretty` | 日志格式：json, pretty |
| upstream_timeout_secs | number | 否 | `60` | 上游请求超时时间（秒） |
| upstream_max_retries | number | 否 | `2` | 上游请求最大重试次数 |
| retry_backoff_ms | number | 否 | `300` | 重试退避时间（毫秒） |

### default 配置

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| vendor | string | 是 | - | 默认供应商标识 |
| base_url | string | 是 | - | 默认目标 API 端点 |
| protocol | string | 是 | - | 默认目标协议 |
| api_key | string | 否* | - | 默认 API Key（直接配置，推荐） |
| api_key_env | string | 否* | - | 默认 API Key 环境变量名（备选） |

*注：`api_key` 和 `api_key_env` 至少需配置一个

---

### 配置示例

```yaml
# ~/.g/config.yaml

models:
  # 供应商 A - OpenRouter
  - pattern: "claude-opus*"
    vendor: "openrouter"
    base_url: "http://192.168.1.205:4000"
    protocol: "openai_chat"
    api_key: "sk-b-XWcjujP7z4Rw6coahHEg"
    model_name: "openrouter/pony-alpha"

  # 供应商 B - 智谱 GLM
  - pattern: "claude-haidu*"
    vendor: "bigmodel"
    base_url: "https://open.bigmodel.cn/api/anthropic"
    protocol: "anthropic_messages"
    api_key: "cb9f699d2e814e45be65cb8ba91b97fb.Ne1Y6nxSRdwPEyCQ"
    model_name: "glm-4.7-flash"

  - pattern: "claude-sonnet*"
    vendor: "bigmodel"
    base_url: "https://open.bigmodel.cn/api/anthropic"
    protocol: "anthropic_messages"
    api_key: "cb9f699d2e814e45be65cb8ba91b97fb.Ne1Y6nxSRdwPEyCQ"
    model_name: "glm-4.7"

# 网关配置
gateway:
  listen_addr: "0.0.0.0:8888"
  log_level: "info"
  log_format: "pretty"
  upstream_timeout_secs: 120
```

---

### 协议类型枚举

**值来源**: llm-converter Protocol 枚举

**支持的协议值**:

| Category | 协议值 | 说明 |
|----------|--------|------|
| Chat | `openai_chat` | OpenAI 聊天协议 |
| Chat | `openai_responses` | OpenAI 响应协议 |
| Chat | `anthropic_messages` | Anthropic 消息协议 |
| Chat | `claude_code` | Claude Code 协议 |
| Chat | `gemini_chat` | Google Gemini 聊天协议 |
| Chat | `ollama_chat` | Ollama 本地聊天协议 |
| Embeddings | `openai_embeddings` | OpenAI 嵌入协议 |
| Embeddings | `huggingface_embeddings` | HuggingFace 嵌入协议 |
| Embeddings | `cohere_embeddings` | Cohere 嵌入协议 |
| Rerank | `jina_rerank` | Jina 重排协议 |
| Rerank | `huggingface_rerank` | HuggingFace 重排协议 |
| Rerank | `cohere_rerank` | Cohere 重排协议 |
| Image | `openai_image` | OpenAI 图像协议 |
| Image | `stable_diffusion` | Stable Diffusion 协议 |
| Image | `replicate_image` | Replicate 图像协议 |
| Image | `midjourney_image` | Midjourney 图像协议 |
| Audio | `openai_audio` | OpenAI 音频协议 |
| Audio | `suno_audio` | Suno 音频协议 |
| Music | `minimax_music15` | MiniMax 音乐协议 |
| Realtime | `openai_realtime` | OpenAI 实时协议 |

---

### 环境变量

| 变量名 | 类型 | 必填 | 说明 |
|--------|------|------|------|
| `G_CONFIG_PATH` | string | 否 | 配置文件路径（默认 ~/.g/config.yaml） |
| `{api_key_env}` | string | 是 | 各供应商的 API Key（配置中指定） |

---

## DATA-GATEWAY-002: 错误响应格式

**关联需求**: REQ-GATEWAY-007

**状态**: ✅ 已实现 [commit: d9408a4]

---

### 错误响应结构

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| error | object | 是 | 错误对象 |
| error.code | string | 是 | 错误码 |
| error.message | string | 是 | 错误消息 |
| error.type | string | 是 | 错误类型 |
| error.details | object | 否 | 额外错误详情 |
| request_id | string | 是 | 请求追踪 ID |

### 错误码定义

| 错误码 | 类型 | HTTP 状态码 | 说明 |
|--------|------|-------------|------|
| `CONFIG_ERROR` | 配置错误 | 500 | 配置文件加载失败 |
| `MODEL_NOT_FOUND` | 路由错误 | 404 | 未找到匹配的模型配置 |
| `PROTOCOL_ERROR` | 协议错误 | 400 | 不支持的协议或协议转换失败 |
| `UPSTREAM_ERROR` | 网络错误 | 502 | 上游供应商请求失败 |
| `TIMEOUT_ERROR` | 网络错误 | 504 | 上游请求超时 |
| `RATE_LIMIT_ERROR` | 网络错误 | 429 | 上游速率限制 |

### 错误响应示例

```json
{
  "error": {
    "code": "MODEL_NOT_FOUND",
    "message": "No matching configuration found for model: unknown-model",
    "type": "routing_error",
    "details": {
      "model": "unknown-model",
      "available_patterns": ["gpt-*", "claude-*", "gemini-*"]
    }
  },
  "request_id": "req_1234567890"
}
```

---

## DATA-GATEWAY-003: 日志格式

**关联需求**: REQ-GATEWAY-007

**状态**: ✅ 已实现 [commit: d9408a4]

---

### 日志字段

| 字段 | 类型 | 说明 |
|------|------|------|
| timestamp | string | ISO 8601 时间戳 |
| level | string | 日志级别 |
| request_id | string | 请求追踪 ID |
| message | string | 日志消息 |
| model | string | 请求的模型名称 |
| vendor | string | 目标供应商 |
| protocol | string | 目标协议 |
| duration_ms | number | 请求处理时长（毫秒） |
| status_code | number | HTTP 响应状态码 |
| usage | object | Token 使用量 |

### 日志示例

```json
{
  "timestamp": "2025-02-10T12:00:00Z",
  "level": "info",
  "request_id": "req_1234567890",
  "message": "Request completed",
  "model": "gpt-4",
  "vendor": "openai",
  "protocol": "openai_chat",
  "duration_ms": 1234,
  "status_code": 200,
  "usage": {
    "prompt_tokens": 100,
    "completion_tokens": 50,
    "total_tokens": 150
  }
}
```
