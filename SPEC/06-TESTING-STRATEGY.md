# 测试策略 (TESTING-STRATEGY)

> 项目：g - AI API Gateway
> 版本：1.0.0
> 最后更新：2025-02-10

---

## 测试环境说明

本项目的测试需要容器环境支持：

- **E2E 测试**: 需要 Docker 容器环境
- **依赖服务**: 需要模拟供应商 API 端点

> 详细规范见: `shared/03-test/TEST-MODES.md`

---

## TEST-GATEWAY-001: 模型路由正向测试

**关联需求**: REQ-GATEWAY-001, REQ-GATEWAY-002

**测试类型**: 正向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 准备配置文件，包含模型路由规则
2. 启动网关服务
3. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "gpt-4", messages: [...]}`
4. 验证请求被正确路由到 OpenAI 端点
5. 验证响应格式正确

**期望结果**:
- HTTP 状态码：200
- 响应包含 OpenAI 格式的 chat.completion
- 日志记录了正确的路由信息

---

## TEST-GATEWAY-002: 前缀匹配路由测试

**关联需求**: REQ-GATEWAY-001

**测试类型**: 正向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 配置 `pattern: "claude-*"` 路由到 Anthropic
2. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "claude-3-opus-20240229", ...}`
3. 验证请求被路由到 Anthropic
4. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "claude-3-sonnet", ...}`
5. 验证请求也被路由到 Anthropic

**期望结果**:
- 两个不同模型都匹配到同一路由规则
- 都被转发到 Anthropic 端点

---

## TEST-GATEWAY-003: 协议转换测试

**关联需求**: REQ-GATEWAY-004, REQ-GATEWAY-005

**测试类型**: 正向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 配置 `pattern: "gemini-*"` 路由到 Google Gemini
2. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "gemini-pro", ...}`
3. 验证网关执行了协议转换（OpenAI → Gemini）
4. 验证响应被转换回 OpenAI 格式

**期望结果**:
- 响应格式符合 OpenAI 规范
- 响应内容正确

---

## TEST-GATEWAY-004: 流式请求测试

**关联需求**: REQ-GATEWAY-006

**测试类型**: 正向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "gpt-4", stream: true, ...}`
2. 验证响应 `Content-Type: text/event-stream`
3. 验证接收到 SSE 数据块
4. 验证最终收到 `data: [DONE]`

**期望结果**:
- 响应 Header 正确
- 接收到流式数据块
- 数据块格式正确

---

## TEST-GATEWAY-005: 模型未找到错误测试

**关联需求**: REQ-GATEWAY-007

**测试类型**: 负向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 调用 `POST http://gateway:8080/v1/chat/completions`，参数 `{model: "unknown-model", ...}`
2. 验证错误响应

**期望结果**:
- HTTP 状态码：404
- 响应包含 `error.code: "MODEL_NOT_FOUND"`
- 响应包含 `request_id`

---

## TEST-GATEWAY-006: 配置错误处理测试

**关联需求**: REQ-GATEWAY-001, REQ-GATEWAY-007

**测试类型**: 负向测试

**E2E 测试粒度**: 服务启动

**测试步骤**（外部命令）:

1. 创建无效的配置文件（格式错误）
2. 尝试启动网关服务
3. 验证服务启动失败并显示错误信息

**期望结果**:
- 服务退出并显示配置错误信息
- 错误日志格式正确

---

## TEST-GATEWAY-007: 协议不支持错误测试

**关联需求**: REQ-GATEWAY-003, REQ-GATEWAY-007

**测试类型**: 负向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 调用不支持的路径，如 `POST http://gateway:8080/v1/unknown`
2. 验证错误响应

**期望结果**:
- HTTP 状态码：404
- 响应包含错误信息

---

## TEST-GATEWAY-008: 健康检查测试

**关联需求**: REQ-GATEWAY-008

**测试类型**: 正向测试

**E2E 测试粒度**: 单 API

**测试步骤**（外部 API）:

1. 调用 `GET http://gateway:8080/health`
2. 验证响应

**期望结果**:
- HTTP 状态码：200
- 响应包含 `{"status": "ok"}`

---

## TEST-GATEWAY-009: 日志记录测试

**关联需求**: REQ-GATEWAY-007

**测试类型**: 正向测试

**E2E 测试粒度**: 服务验证

**测试步骤**（外部验证）:

1. 发送一个测试请求
2. 检查网关日志输出
3. 验证日志包含必需字段

**期望结果**:
- 日志包含：timestamp, level, request_id, model, vendor, duration_ms
- 日志格式为 JSON（当配置 `log_format: json`）

---

## TEST-GATEWAY-010: 并发请求测试

**关联需求**: REQ-GATEWAY-002, REQ-GATEWAY-004

**测试类型**: 正向测试

**E2E 测试粒度**: 压力测试

**测试步骤**（外部 API）:

1. 并发发送 100 个请求
2. 验证所有请求都收到响应
3. 验证 request_id 各不相同

**期望结果**:
- 所有请求成功
- 无 request_id 冲突
- 响应时间在合理范围内

---

## 测试用例与 REQ 关联矩阵

| REQ ID | 关联 TEST |
|--------|-----------|
| REQ-GATEWAY-001 | TEST-GATEWAY-001, TEST-GATEWAY-002, TEST-GATEWAY-006 |
| REQ-GATEWAY-002 | TEST-GATEWAY-001, TEST-GATEWAY-010 |
| REQ-GATEWAY-003 | TEST-GATEWAY-007 |
| REQ-GATEWAY-004 | TEST-GATEWAY-001, TEST-GATEWAY-003 |
| REQ-GATEWAY-005 | TEST-GATEWAY-001, TEST-GATEWAY-003 |
| REQ-GATEWAY-006 | TEST-GATEWAY-004 |
| REQ-GATEWAY-007 | TEST-GATEWAY-005, TEST-GATEWAY-006, TEST-GATEWAY-007, TEST-GATEWAY-009 |
| REQ-GATEWAY-008 | TEST-GATEWAY-008 |

---

## 🚨 E2E 测试容器环境要求

### docker-compose.debug.yml 结构

```yaml
services:
  gateway:
    build: .
    ports:
      - "8080:8080"
    volumes:
      - ./config:/app/config:ro
      - ./tests/fixtures:/app/tests:ro
    environment:
      - G_CONFIG_PATH=/app/config/test.yaml
      - RUST_LOG=debug

  mock-openai:
    image: mockserver/mockserver:latest
    ports:
      - "1080:1080"
    environment:
      - MOCKSERVER_PROPERTY_FILE=/config/mockserver.properties

  e2e-runner:
    image: rust:latest
    volumes:
      - ./tests:/app/tests
      - ./target:/app/target
    working_dir: /app
    command: cargo test --test e2e
    depends_on:
      - gateway
      - mock-openai
```

### 容器访问规则

- 网关服务: `http://gateway:8080`
- Mock 服务: `http://mock-openai:1080`
- 禁止使用 `localhost`
