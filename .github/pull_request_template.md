## 变更内容

- 目的：
- 影响模块：
- 待办 ID（如有）：
- 对应回归编号：

## 验证

- [ ] `scripts/quality.ps1` 通过
- [ ] 新增或修复的行为有自动化测试；无法自动化时已更新 `docs/REGRESSION-TEST-PLAN.md`
- [ ] 已按变更影响映射执行对应人工回归项并记录结果
- [ ] 未降低 `scripts/verify-test-baseline.ps1` 中的测试数量或 Quality 工作流中的覆盖率下限
- [ ] 涉及剪贴板时已执行 `scripts/quality.ps1 -ClipboardRoundTrip`
- [ ] 涉及钩子、焦点或 Shell 时已验证 ChatGPT/Edge、任务栏右键和高权限窗口返回场景
- [ ] 涉及 UI 时已验证浅色/深色、100%/150%/200% DPI
- [ ] 涉及性能时已记录空闲 CPU、私有内存、工作集、线程和句柄
- [ ] 新问题已列入 `TODO.md`，已完成项已移到 `CHANGELOG.md`「未发布」，发布时补齐 `docs/releases/` 对应版本说明
- [ ] `scripts/verify-docs.ps1` 通过；未执行的实机验证已说明原因
