# Issue 025: 子代理代码规范审查重构与全仓库文档修订

状态：Todo
优先级：P0
依赖：`024`

## 任务清单

1. **子代理深度 Code Review 与重构**：
   - 启动 `self` 子代理，完整阅读 `./skill/rust.md`，对 `mpath-obfs`、`mpath-boot`、`mpath-core` 改动、`mpath-qio/src/mux.rs`、`mpath-ssh` 改动、`bbb-term`、`bbb` 逐模块审查：
     - 消除重复逻辑与冗余分配、单遍迭代与零拷贝检查；
     - 状态机闭环与边界条件检查；
     - 严格执行复数命名禁用、极简 `pub` 导出、`error.rs` 透明错误转发、零 `Arc`/`Mutex`/`Atomic*`；
     - 修复所有发现问题并重跑 `./sh/clippy.sh` 与 `./test.sh`。

2. **按 `./skill/doc.md` 编写与修订文档**：
   - 为 `mpath-obfs`、`mpath-boot`、`bbb-term`、`bbb` 完善 `Cargo.toml` 英文描述/关键词、`examples/` 示例、`i18n/zh/README.md` 与 `README.mdt`（未发布 crate 清理 crates.io/docs.rs 徽章）。
   - `bbb/i18n/zh/README.md` 使用 `${ ./bench/overview.md }` 与 `${ ./bench/detail.md }` 递归包含实机基准章节，详细说明命令行参数与架构。
   - 更新根目录 `i18n/zh/README.md` 与 `issue/index.md`。
   - 向用户汇报工作小结与文档供审阅（审批后再执行 `i18n-site` 与 `bun x mdt`）。

## 验收标准

- 子代理审查重构完毕，`./sh/clippy.sh` 与 `./test.sh` 零警告全绿。
- 文档符合 `skill/doc.md` 与 `skill/bench.md` 规范。
