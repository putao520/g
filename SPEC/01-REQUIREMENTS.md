# 功能需求 (REQUIREMENTS)

> 项目：g - AI API Gateway
> 版本：1.0.0
> 最后更新：2025-02-10

---

## REQ-GATEWAY-001: 模型路由配置管理

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: DATA-GATEWAY-001, ARCH-GATEWAY-001

**实现位置**: `src/config.rs`

**功能描述**:

支持通过配置文件定义模型到目标供应商的映射关系。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 配置文件位置 | `~/.g/config.yaml` 或通过环境变量 `G_CONFIG_PATH` 指定 |
| 配置格式 | YAML |
| 模型映射 | 支持前缀匹配，如 `gpt-*` 匹配所有以 `gpt-` 开头的模型 |
| 供应商配置 | 包含 base_url、protocol、api_key 环境变量名 |
| 默认端点 | 当模型未匹配时使用默认配置 |
| 热重载 | 配置文件修改后自动重载（可选） |

**配置规范**:

```yaml
# 配置结构（表格形式）

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| models | array | 是 | 模型路由配置数组 |
| models[].pattern | string | 是 | 模型名称模式（支持前缀匹配 *） |
| models[].vendor | string | 是 | 供应商标识 |
| models[].base_url | string | 是 | 目标 API 端点 |
| models[].protocol | string | 是 | 目标协议类型 |
| models[].api_key_env | string | 是 | API Key 环境变量名 |
| gateway.listen_addr | string | 否 | 网关监听地址（默认 0.0.0.0:8080） |
| gateway.log_level | string | 否 | 日志级别（默认 info） |
| default | object | 否 | 默认端点配置 |
```

---

## REQ-GATEWAY-002: 请求接收与解析

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/gateway.rs:46-95`

**功能描述**:

接收客户端 HTTP 请求，解析出模型名称和请求类型。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 路径透传 | 支持所有 OpenAI 标准路径（/v1/chat/completions, /v1/embeddings 等） |
| 方法支持 | GET, POST, DELETE（根据具体端点） |
| 请求体解析 | 从 JSON 请求体中提取 `model` 字段 |
| 查询参数解析 | 支持从 URL 参数提取模型名称 |
| Header 转发 | 保留客户端原始 Header（除 Host 等） |

---

## REQ-GATEWAY-003: 协议自动检测

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/gateway.rs:58-61`

**功能描述**:

根据请求路径和 HTTP 方法自动检测请求协议类型。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 路径映射 | 根据请求路径确定 Category（Chat, Embeddings 等） |
| 协议识别 | 识别客户端使用的协议类型（默认 OpenAI 兼容） |
| 路由规则 | 使用 llm-converter 的 protocol_routes 模块 |
| 未知路径 | 返回 404 错误 |

**支持路径**（使用 llm-converter 协议路由）:

| 路径 | Category | 协议 |
|------|----------|------|
| /v1/chat/completions | Chat | OpenAIChat |
| /v1/messages | Chat | AnthropicMessages |
| /v1/embeddings | Embeddings | OpenAIEmbeddings |
| /v1/images/generations | Image | OpenAIImage |

---

## REQ-GATEWAY-004: 协议转换与转发

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001, API-GATEWAY-001

**实现位置**: `src/gateway.rs:114-125,381-438`

**功能描述**:

将客户端请求转换为目标供应商协议格式，并转发到目标端点。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 协议转换 | 使用 llm-converter LlmConverter 进行协议转换 |
| 同类别转换 | 只允许同类别协议转换（Chat → Chat） |
| 请求构建 | 根据目标协议构建请求 |
| API Key 获取 | 从环境变量读取目标供应商的 API Key |
| 超时控制 | 可配置请求超时时间 |
| 重试机制 | 可配置失败重试次数 |

**转换流程**:

```
客户端请求（协议A）
    ↓
解析模型名称 → 查找目标配置（协议B）
    ↓
llm-converter.convert_request(A → B)
    ↓
构建目标请求
    ↓
llm-converter Client 发送到目标端点
```

---

## REQ-GATEWAY-005: 响应转换与返回

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/gateway.rs:233-276`

**功能描述**:

将目标供应商的响应转换回客户端协议格式，并返回给客户端。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 响应转换 | 使用 llm-converter 转换响应格式 |
| 状态码映射 | 正确映射 HTTP 状态码 |
| 错误处理 | 统一错误响应格式 |
| Header 转发 | 保留目标供应商的有用 Header |
| Usage 计费 | 保留 token 使用量信息 |

---

## REQ-GATEWAY-006: 流式请求支持

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/gateway.rs:278-379`

**功能描述**:

支持 SSE (Server-Sent Events) 流式响应，实时转发数据块。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 流式检测 | 根据请求中 `stream: true` 判断是否流式 |
| 协议转换 | 使用 llm-converter 流式转换 API |
| 实时转发 | 接收数据块后立即转换并转发 |
| 连接管理 | 正确处理客户端断开连接 |
| 错误处理 | 流式传输中的错误不影响已发送数据 |

---

## REQ-GATEWAY-007: 错误处理与日志

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/error.rs`, `src/gateway.rs:180-192`

**功能描述**:

完善的错误处理和结构化日志记录。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 错误分类 | 配置错误、路由错误、转换错误、网络错误 |
| 错误响应 | 统一 JSON 格式错误响应 |
| 日志级别 | DEBUG, INFO, WARN, ERROR |
| 请求日志 | 记录每个请求的模型、目标、耗时、token 用量 |
| 结构化日志 | JSON 格式日志输出 |

**错误响应格式**:

| 字段 | 类型 | 说明 |
|------|------|------|
| error | object | 错误对象 |
| error.code | string | 错误码 |
| error.message | string | 错误消息 |
| error.type | string | 错误类型 |
| request_id | string | 请求追踪 ID |

---

## REQ-GATEWAY-008: 健康检查

**状态**: ✅ 已实现 [commit: 9ec8193]

**关联设计**: ARCH-GATEWAY-001

**实现位置**: `src/server.rs:9-11,20-22`

**功能描述**:

提供健康检查端点用于监控服务状态。

**验收标准**:

| 验收项 | 说明 |
|--------|------|
| 端点路径 | /health 或 /ping |
| 响应格式 | JSON 简单响应 |
| 状态检查 | 检查配置加载状态、依赖服务状态 |

---

## 需求总结

| REQ ID | 功能 | 优先级 |
|--------|------|--------|
| REQ-GATEWAY-001 | 模型路由配置管理 | 必须 |
| REQ-GATEWAY-002 | 请求接收与解析 | 必须 |
| REQ-GATEWAY-003 | 协议自动检测 | 必须 |
| REQ-GATEWAY-004 | 协议转换与转发 | 必须 |
| REQ-GATEWAY-005 | 响应转换与返回 | 必须 |
| REQ-GATEWAY-006 | 流式请求支持 | 必须 |
| REQ-GATEWAY-007 | 错误处理与日志 | 必须 |
| REQ-GATEWAY-008 | 健康检查 | 可选 |
