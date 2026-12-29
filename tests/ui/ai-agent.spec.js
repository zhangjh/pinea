const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, callsOf, emit, makeSnapshot } = h;

const AI_ON = {
  enabled: true,
  key_configured: true,
  context_enabled: true,
  model: 'gpt-4o-mini',
};

async function openAgentPanel(page, opts = { ai: AI_ON }) {
  await boot(page, makeSnapshot(), opts);
  await page.locator('[data-action="open-ai-panel"]').click();
  await page.locator('#ai-mode [data-mode="task"]').click();
  return page.locator('#ai-agent-body');
}

test.describe('任务代理面板（P1-2 Task Agent 最小闭环）', () => {
  test('问答/任务模式切换互斥', async ({ page }) => {
    await openAgentPanel(page);
    await expect(page.locator('#ai-agent-body')).toBeVisible();
    await expect(page.locator('#ai-chat-body')).toBeHidden();
    await expect(page.locator('#ai-mode [data-mode="task"]')).toHaveClass(/on/);
    await expect(page.locator('[data-action="ai-agent-run"]')).toBeEnabled();

    await page.locator('#ai-mode [data-mode="chat"]').click();
    await expect(page.locator('#ai-chat-body')).toBeVisible();
    await expect(page.locator('#ai-agent-body')).toBeHidden();
    await expect(page.locator('#ai-messages')).toContainText('就当前页提问');
  });

  test('开始任务：提交目标与当前标签，界面进入运行态', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '把价格最低的套餐加入购物车');
    await page.locator('[data-action="ai-agent-run"]').click();

    await expect.poll(async () => lastCall(page, 'ai_agent_start')).toEqual({
      goal: '把价格最低的套餐加入购物车',
      tabId: expect.any(String),
    });
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect(page.locator('[data-action="ai-agent-run"]')).toHaveCount(0);
    await expect(page.locator('#ai-agent-body')).toContainText('正在读取页面并规划');
  });

  test('步骤事件按步号更新，展示动作、理由与结果', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '提交搜索');
    await page.locator('[data-action="ai-agent-run"]').click();

    await emit(page, 'agent-step', {
      taskId: 't-test',
      step: 1,
      action: 'click',
      ref: 'e2',
      name: '提交订单',
      thought: '页面出现订单摘要，准备提交',
      permission: 'confirm',
      status: 'ok',
      detail: 'clicked',
    });
    const step = page.locator('.ai-agent-step');
    await expect(step).toHaveCount(1);
    await expect(step).toContainText('点击');
    await expect(step).toContainText('「提交订单」');
    await expect(step).toContainText('页面出现订单摘要');
    await expect(step).toContainText('已确认');

    // 同一步号的后续事件替换而不是追加。
    await emit(page, 'agent-step', {
      taskId: 't-test',
      step: 1,
      action: 'click',
      ref: 'e2',
      name: '提交订单',
      thought: '页面出现订单摘要，准备提交',
      permission: 'auto',
      status: 'error',
      detail: '元素不存在或页面已变化',
    });
    await expect(page.locator('.ai-agent-step')).toHaveCount(1);
    await expect(page.locator('.ai-agent-step')).toContainText('元素不存在');
  });

  test('人工确认卡片：允许与拒绝分别回传', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '删除条目');
    await page.locator('[data-action="ai-agent-run"]').click();

    const confirm = {
      taskId: 't-test',
      step: 3,
      action: 'click',
      ref: 'e9',
      name: '删除',
      text: '',
      reason: '「删除」属于提交/支付/发送/删除类操作',
      thought: '需要删除这条记录',
    };
    await emit(page, 'agent-confirm', confirm);
    await expect(page.locator('.ai-agent-confirm')).toContainText('需要你确认这一步');
    await expect(page.locator('.ai-agent-confirm')).toContainText('「删除」');
    await expect(page.locator('#ai-agent-body')).toContainText('等待你确认');

    await page.locator('[data-action="ai-agent-approve"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_confirm')).toEqual({
      taskId: 't-test',
      decision: 'approve',
    });
    await expect(page.locator('.ai-agent-confirm')).toHaveCount(0);

    await emit(page, 'agent-confirm', { ...confirm, step: 4 });
    await page.locator('[data-action="ai-agent-deny"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_confirm')).toEqual({
      taskId: 't-test',
      decision: 'deny',
    });
  });

  test('终局状态：完成摘要与可重新开始', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '查询订单状态');
    await page.locator('[data-action="ai-agent-run"]').click();

    await emit(page, 'agent-state', {
      taskId: 't-test',
      state: 'done',
      step: 4,
      summary: '已找到订单状态：已发货',
      error: '',
    });
    await expect(page.locator('.ai-agent-summary')).toContainText('已找到订单状态');
    await expect(page.locator('[data-action="ai-agent-run"]')).toBeVisible();
    await expect(page.locator('[data-action="ai-agent-stop"]')).toHaveCount(0);
  });

  test('停止按钮触发一键熔断', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '继续翻页');
    await page.locator('[data-action="ai-agent-run"]').click();
    await page.locator('[data-action="ai-agent-stop"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_cancel')).toEqual({ taskId: 't-test' });
    await expect(page.locator('#ai-agent-body')).toContainText('正在停止');
  });

  test('未配置 AI 时禁用开始并提示配置', async ({ page }) => {
    await openAgentPanel(page, {});
    await expect(page.locator('[data-action="ai-agent-run"]')).toBeDisabled();
    await expect(page.locator('#ai-agent-body')).toContainText('尚未启用 AI');
  });

  test('任务内页面跳转不熔断，切换标签才熔断', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '继续填表');
    await page.locator('[data-action="ai-agent-run"]').click();
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect.poll(async () => lastCall(page, 'ai_agent_start')).toEqual({
      goal: '继续填表',
      tabId: expect.any(String),
    });

    // 同一标签内导航（任务正常推进）：不停止任务。
    await h.pushSnapshot(
      page,
      "const all = snap.groups.flatMap(g => g.nodes).concat(snap.pinned); const n = all.find(x => x.id === snap.active_tab); if (n) { n.url = 'https://example.com/next'; n.title = '下一步示例'; }"
    );
    await expect(page.locator('#ai-panel')).toContainText('下一步示例');
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect.poll(async () => callsOf(page, 'ai_agent_cancel')).toHaveLength(0);

    // 切换标签：绑定关系失效，任务熔断。
    await h.pushSnapshot(page, "snap.active_tab = 'n2';");
    await expect(page.locator('#ai-panel')).toContainText('Mozilla 开发者网络');
    await expect.poll(async () => lastCall(page, 'ai_agent_cancel')).toEqual({
      taskId: expect.any(String),
    });
  });

  test('开始失败时回显错误且退出运行态', async ({ page }) => {
    await openAgentPanel(page, { ai: AI_ON, aiAgentError: '已有任务在运行，请先停止' });
    await page.fill('#ai-agent-goal', '继续');
    await page.locator('[data-action="ai-agent-run"]').click();
    await expect(page.locator('.ai-agent-err')).toContainText('已有任务在运行');
    await expect(page.locator('[data-action="ai-agent-run"]')).toBeVisible();
    await expect.poll(async () => callsOf(page, 'ai_agent_start')).toHaveLength(1);
  });
});
