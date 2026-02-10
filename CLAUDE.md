# CLAUDE.md - 项目配置

> 项目：g - AI API Gateway
> 最后更新：2025-02-10

---

## SPEC 位置

```
./SPEC/
├── 01-REQUIREMENTS.md      # 功能需求（REQ-GATEWAY-XXX）
├── 02-ARCHITECTURE.md      # 架构设计（ARCH-GATEWAY-XXX）
├── 03-DATA-STRUCTURE.md    # 数据结构（DATA-GATEWAY-XXX）
├── 04-API-DESIGN.md        # API/协议设计（API-GATEWAY-XXX）
└── 06-TESTING-STRATEGY.md  # 测试策略（TEST-GATEWAY-XXX）
```

---

## 项目概述

AI API 网关，基于 llm-converter 库实现，支持按模型名称路由到不同供应商，自动进行协议转换。

---

## 技术栈

| 类别 | 技术 |
|------|------|
| 语言 | Rust (edition 2024) |
| 协议转换 | llm-converter (~/code/rust/llm-converter) |
| 配置格式 | YAML |
| 部署 | 单机服务 |

---

## 外部依赖

### llm-converter 库

**路径**: `~/code/rust/llm-converter`

**本地引用方式**:
```toml
[dependencies]
llm-converter = { path = "../llm-converter" }
```

**关键模块**:
- `protocol`: Protocol 枚举定义
- `protocol_routes`: 路径到协议的映射 (`match_path()`)
- `client`: HTTP 客户端
- `converter`: 协议转换器 (`LlmConverter`)

---

## 配置文件

**默认位置**: `~/.g/config.yaml`

**环境变量**: `G_CONFIG_PATH` 可覆盖默认路径

**配置格式**: 详见 `SPEC/03-DATA-STRUCTURE.md`

---

## 开发检查清单

### 开发前
- [ ] 阅读 SPEC/01-REQUIREMENTS.md 了解需求
- [ ] 阅读 SPEC/02-ARCHITECTURE.md 了解架构
- [ ] 阅读 SPEC/04-API-DESIGN.md 了解协议设计
- [ ] 熟悉 llm-converter 库接口

### 开发中
- [ ] 使用 llm-converter 进行协议检测（`protocol_routes::match_path()`）
- [ ] 使用 llm-converter 进行协议转换（`LlmConverter`）
- [ ] 支持流式响应
- [ ] 完整错误处理

### 开发后
- [ ] 单元测试覆盖
- [ ] 代码审查

---

## 测试

### 单元测试
```bash
cargo test
```

### 本机集成测试

**步骤1: 准备配置文件**
```bash
# 创建配置目录
mkdir -p ~/.g

# 复制配置文件
cp config/example.yaml ~/.g/config.yaml

# 编辑配置，填入真实的 API Key
vim ~/.g/config.yaml
```

**步骤2: 启动网关**
```bash
# 方式1: 直接运行
cargo run

# 方式2: 先编译再运行（更快）
cargo build --release
./target/release/g
```

**步骤3: 发送测试请求**
```bash
# 健康检查
curl http://localhost:8080/health

# Chat Completions
curl -X POST http://localhost:8080/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
    "model": "gpt-4o",
    "messages": [{"role": "user", "content": "Hello"}]
  }'
```

---

## 职责边界

| 内容 | 负责技能 |
|------|----------|
| SPEC 设计/修改 | /architect |
| 代码实现 | /programmer |
| 单元测试 | /programmer |
