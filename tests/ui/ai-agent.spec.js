const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, callsOf, emit, makeSnapshot, NOW, pushSnapshot } = h;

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

  test('任务内跳转与切换标签都不熔断，切回后仍见实时进度', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '继续填表');
    await page.locator('[data-action="ai-agent-run"]').click();
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect.poll(async () => lastCall(page, 'ai_agent_start')).toEqual({
      goal: '继续填表',
      tabId: expect.any(String),
    });

    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'click', ref: 'e1', name: '继续',
      permission: 'auto', status: 'ok', detail: 'clicked',
    });
    await h.pushSnapshot(
      page,
      "const all = snap.groups.flatMap(g => g.nodes).concat(snap.pinned); const n = all.find(x => x.id === snap.active_tab); if (n) { n.url = 'https://example.com/next'; n.title = '下一步示例'; }"
    );
    await expect(page.locator('#ai-panel')).toContainText('下一步示例');
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();

    // 切换标签：任务继续在绑定标签执行，其他标签不显示该任务的运行态。
    await h.pushSnapshot(page, "snap.active_tab = 'n2';");
    await expect(page.locator('#ai-panel')).toContainText('Mozilla 开发者网络');
    await expect(page.locator('[data-action="ai-agent-stop"]')).toHaveCount(0);
    await expect(page.locator('.ai-agent-step')).toHaveCount(0);
    await expect.poll(async () => callsOf(page, 'ai_agent_cancel')).toHaveLength(0);

    await emit(page, 'agent-step', {
      taskId: 't-test', step: 2, action: 'extract', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已读取 320 字',
    });
    await expect(page.locator('.ai-agent-step')).toHaveCount(0);

    // 切回原标签：运行态与实时步骤仍在，任务未被打断。
    await h.pushSnapshot(page, "snap.active_tab = 'n1';");
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect(page.locator('.ai-agent-step')).toHaveCount(2);
    await expect(page.locator('#ai-agent-body')).toContainText('已读取 320 字');
    await expect.poll(async () => callsOf(page, 'ai_agent_cancel')).toHaveLength(0);
  });

  test('收起并重新打开面板不中断任务', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '后台跑一会儿');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'scroll', dy: 400,
      permission: 'auto', status: 'ok', detail: 'moved=400',
    });

    await page.locator('[data-action="close-ai-panel"]').click();
    await expect(page.locator('#ai-panel')).toBeHidden();
    await expect.poll(async () => callsOf(page, 'ai_agent_cancel')).toHaveLength(0);

    await page.locator('[data-action="open-ai-panel"]').click();
    await expect(page.locator('#ai-agent-body')).toBeVisible();
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect(page.locator('#ai-agent-body')).toContainText('moved=400');
    await expect(page.locator('#ai-agent-body')).toContainText('后台跑一会儿');
  });

  test('空白起始页也能发起任务：无绑定标签、运行态跨标签保持', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON });
    // 模拟起始页：没有活动标签
    await pushSnapshot(page, 'snap.active_tab = null;');
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-mode [data-mode="task"]').click();
    await page.fill('#ai-agent-goal', '对比三家云主机价格');
    await page.locator('[data-action="ai-agent-run"]').click();

    await expect
      .poll(async () => lastCall(page, 'ai_agent_start'))
      .toEqual({ goal: '对比三家云主机价格', tabId: null });

    // 后端用 open 自建任务标签：标签条与步骤照常出现
    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [{ ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' }],
      current: 'n1',
    });
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'open', tab: 't1', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已打开并载入 t1',
    });
    await expect(page.locator('.ai-agent-step')).toContainText('开标签');
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();

    // 用户切到 Agent 打开的标签：运行态恢复，全局运行条隐藏
    await pushSnapshot(page, "snap.active_tab = 'n1';");
    await expect(page.locator('.ai-agent-step')).toHaveCount(1);
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect(page.locator('.ai-agent-runbar')).toHaveCount(0);

    // 切到无关标签：面板回到该标签，顶部出现全局运行条（起始页发起的任务也一样）
    await pushSnapshot(page, "snap.active_tab = 'n3';");
    await expect(page.locator('.ai-agent-runbar')).toBeVisible();
    await expect(page.locator('[data-action="ai-agent-global-view"]')).toBeVisible();

    // 点「查看」回到任务标签：运行态与步骤恢复
    await page.locator('[data-action="ai-agent-global-view"]').click();
    await expect(page.locator('.ai-agent-step')).toHaveCount(1);
  });

  test('起始页发起：任务完成后面板退出运行态并显示结果', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON });
    await pushSnapshot(page, 'snap.active_tab = null;');
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-mode [data-mode="task"]').click();
    await page.fill('#ai-agent-goal', '对比三家云主机价格');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [{ ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' }],
      current: 'n1',
    });
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'extract', tab: 't1', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '三家价格：29/35/42',
    });
    await emit(page, 'agent-state', { taskId: 't-test', state: 'done', step: 2, summary: '最低 ¥29' });

    await expect(page.locator('.ai-agent-status')).toContainText('任务完成');
    await expect(page.locator('[data-action="ai-agent-stop"]')).toHaveCount(0);
    await expect(page.locator('[data-action="ai-agent-run"]')).toContainText('继续执行');
    await expect(page.locator('.ai-agent-summary')).toContainText('¥29');
    await expect(page.locator('.ai-agent-runbar')).toHaveCount(0);
  });

  test('Agent 切标签时面板跟随：前台标签变化不冲掉运行态', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '跨站比价');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'scroll', tab: 't1', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已滚动 600px',
    });

    // 真实顺序：后端先登记任务标签（agent-tabs），再 activate 新标签（state-changed）
    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [
        { ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' },
        { ref: 't2', tabId: 'n2', title: 'Mozilla 开发者网络', url: 'https://developer.mozilla.org/' },
      ],
      current: 'n2',
    });
    await pushSnapshot(page, "snap.active_tab = 'n2';");

    // 面板仍显示同一任务的步骤，停止可用，标签条高亮 t2
    await expect(page.locator('.ai-agent-step')).toHaveCount(1);
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
    await expect(page.locator('.ai-agent-tabs .on')).toContainText('t2');

    // 用户手动切到无关标签：仍保持只读隔离（不显示该任务的停止按钮）
    await pushSnapshot(page, "snap.active_tab = 'n3';");
    await expect(page.locator('[data-action="ai-agent-stop"]')).toHaveCount(0);
  });

  test('静默执行：切到其他标签仍有全局运行条，可停止/确认', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '把最低价套餐加入购物车');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [{ ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' }],
      current: 'n1',
    });
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'click', tab: 't1', ref: 'e3', name: '选中最便宜套餐',
      permission: 'auto', status: 'ok', detail: '已选中',
    });

    // 用户切到无关标签：面板只读，但顶部出现全局运行条
    await pushSnapshot(page, "snap.active_tab = 'n3';");
    const bar = page.locator('.ai-agent-runbar');
    await expect(bar).toBeVisible();
    await expect(bar).toContainText('正在执行第 1 步');
    await expect(bar.locator('[data-action="ai-agent-global-stop"]')).toBeVisible();

    // 需要人工确认的步骤：确认卡片也走全局，不再因切走而超时自动拒绝
    await emit(page, 'agent-confirm', {
      taskId: 't-test', step: 2, action: 'click', name: '提交订单', reason: '提交/付款前需要你确认',
    });
    const confirmBar = page.locator('.ai-agent-runbar-confirm');
    await expect(confirmBar).toContainText('提交订单');
    await confirmBar.locator('[data-action="ai-agent-global-approve"]').click();
    await expect
      .poll(async () => lastCall(page, 'ai_agent_confirm'))
      .toEqual({ taskId: 't-test', decision: 'approve' });

    // 后端在需要确认时会自动切到任务标签：切过去后确认卡片出现在面板里
    await emit(page, 'agent-confirm', {
      taskId: 't-test', step: 3, action: 'click', name: '提交订单', reason: '提交/付款前需要你确认',
    });
    await pushSnapshot(page, "snap.active_tab = 'n1';");
    const panelConfirm = page.locator('#ai-agent-body .ai-agent-confirm');
    await expect(panelConfirm).toContainText('提交订单');
    await panelConfirm.locator('[data-action="ai-agent-deny"]').click();
    await expect
      .poll(async () => lastCall(page, 'ai_agent_confirm'))
      .toEqual({ taskId: 't-test', decision: 'deny' });

    // 已经在任务标签上：全局运行条隐藏，用面板里的停止按钮
    await expect(page.locator('.ai-agent-runbar')).toHaveCount(0);
    await page.locator('[data-action="ai-agent-stop"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_cancel')).toEqual({ taskId: 't-test' });

    // 任务终止后运行条消失
    await emit(page, 'agent-state', { taskId: 't-test', state: 'cancelled', step: 2, summary: '' });
    await expect(page.locator('.ai-agent-runbar')).toHaveCount(0);
  });

  test('任务中断后可继续：续跑带上原目标、任务标签与已完成步骤', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '把最低价套餐加入购物车');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [{ ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' }],
      current: 'n1',
    });
    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'scroll', tab: 't1', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已滚动 600px',
    });
    // 任务因需要人工接管而中断
    await emit(page, 'agent-state', { taskId: 't-test', state: 'ask', step: 1, summary: '' });
    const run = page.locator('[data-action="ai-agent-run"]');
    await expect(run).toContainText('继续执行');
    await expect(page.locator('[data-action="ai-agent-new"]')).toBeVisible();

    // 输入「继续」再提交：不是新任务，而是带上下文的续跑
    await page.fill('#ai-agent-goal', '继续');
    await run.click();
    await expect.poll(async () => lastCall(page, 'ai_agent_start')).toMatchObject({
      goal: '把最低价套餐加入购物车',
      tabId: null,
      resume: {
        origin: 'n1',
        current: 'n1',
        note: '继续',
        tabs: [{ tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' }],
        steps: [{ step: 1, action: 'scroll', tab: 't1', status: 'ok' }],
      },
    });
    // 续跑不清空已完成步骤，且重新进入运行态
    await expect(page.locator('.ai-agent-step')).toHaveCount(1);
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();

    // 点「新任务」清空续跑上下文
    await emit(page, 'agent-state', { taskId: 't-test', state: 'cancelled', step: 2, summary: '' });
    await page.locator('[data-action="ai-agent-new"]').click();
    await expect(page.locator('.ai-agent-step')).toHaveCount(0);
    await expect(page.locator('[data-action="ai-agent-run"]')).toContainText('开始执行');
  });

  test('多标签任务：标签条展示任务标签与当前标签，点击切到对应标签', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '跨站比价');
    await page.locator('[data-action="ai-agent-run"]').click();

    await emit(page, 'agent-tabs', {
      taskId: 't-test',
      tabs: [
        { ref: 't1', tabId: 'n1', title: '示例结算页', url: 'https://example.com/a' },
        { ref: 't2', tabId: 'n2', title: 'Mozilla 开发者网络', url: 'https://developer.mozilla.org/' },
      ],
      current: 'n2',
    });
    const strip = page.locator('.ai-agent-tabs');
    await expect(strip).toBeVisible();
    await expect(strip.locator('.ai-agent-tab')).toHaveCount(2);
    await expect(strip.locator('.ai-agent-tab.on')).toContainText('t2');
    await expect(strip).toContainText('Mozilla 开发者网络');

    await page.locator('.ai-agent-tab', { hasText: 't1' }).click();
    await expect.poll(async () => lastCall(page, 'activate_tab')).toEqual({ id: 'n1' });
  });

  test('多标签动作在步骤里标注所属标签', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '打开第二个候选页');
    await page.locator('[data-action="ai-agent-run"]').click();

    await emit(page, 'agent-step', {
      taskId: 't-test', step: 1, action: 'open', tab: 't2', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已打开并载入 t2',
    });
    const step = page.locator('.ai-agent-step');
    await expect(step).toContainText('开标签');
    await expect(step.locator('.ai-agent-tabref')).toHaveText('t2');
    await expect(step).toContainText('已打开并载入 t2');

    await emit(page, 'agent-step', {
      taskId: 't-test', step: 2, action: 'switch', tab: 't1', ref: '', name: '',
      permission: 'auto', status: 'ok', detail: '已切换到 t1「示例结算页」',
    });
    await expect(page.locator('.ai-agent-step')).toHaveCount(2);
    await expect(page.locator('.ai-agent-step').nth(1)).toContainText('切换标签');
  });

  test('历史任务列表与步骤回放：非绑定标签为只读模式', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      agentTasks: [
        { taskId: 't-old', goal: '汇总价格', tabId: 'n2', state: 'done', step: 3, createdAt: NOW },
        { taskId: 't-older', goal: '查询订单', tabId: 'n2', state: 'interrupted', step: 2, createdAt: NOW - 1000 },
      ],
      agentTaskDetails: {
        't-old': {
          task: {
            taskId: 't-old', goal: '汇总价格', tabId: 'n2', state: 'done', step: 3,
            summary: '**最低价 ¥29**\n\n| 站点 | 价格 |\n|---|---|\n| A | ¥29 |',
          },
          steps: [
            { step: 0, action: 'start', detail: '汇总价格', outcome: 'start' },
            { step: 1, action: 'extract', target: '', detail: '已读取 120 字', outcome: 'ok' },
            { step: 2, action: 'done', target: '', detail: '最低价 ¥29', outcome: 'ok' },
            { step: 3, action: 'finish', detail: 'done', outcome: 'done' },
          ],
        },
      },
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-mode [data-mode="task"]').click();
    await page.locator('[data-action="ai-agent-history"]').click();

    await expect.poll(async () => lastCall(page, 'ai_agent_tasks')).toEqual({});
    await expect(page.locator('.ai-agent-hist-item')).toHaveCount(2);
    await expect(page.locator('.ai-agent-history')).toContainText('汇总价格');
    await expect(page.locator('.ai-agent-history')).toContainText('已中断');

    await page.locator('.ai-agent-hist-item[data-task-id="t-old"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_task_detail')).toEqual({ taskId: 't-old' });
    // 详情里先给执行结果（Markdown 渲染），再给步骤
    const hist = page.locator('.ai-agent-history');
    await expect(hist.locator('.ai-agent-summary')).toContainText('最低价');
    await expect(hist.locator('.ai-agent-summary strong')).toContainText('最低价 ¥29');
    await expect(hist.locator('.ai-agent-summary table.ai-md-table')).toHaveCount(1);
    await expect(hist).toContainText('最低价 ¥29');
    await expect(hist.locator('.ai-agent-hist-state')).toContainText('完成');
    // 默认只看结果：过程折叠，可展开
    await expect(hist.locator('.ai-agent-step')).toHaveCount(0);
    await expect(hist.locator('.ai-agent-hist-toggle')).toContainText('查看过程（2 步）');
    await hist.locator('.ai-agent-hist-toggle').click();
    await expect(hist.locator('.ai-agent-step')).toHaveCount(2);
    await expect(hist.locator('.ai-agent-hist-toggle')).toContainText('收起过程');
    await expect(page.locator('.ai-agent-readonly')).toContainText('只读模式');
    await expect(page.locator('[data-action="ai-agent-history-resume"]')).toHaveCount(0);

    // 切到绑定标签：不再只读，可回到任务。
    await h.pushSnapshot(page, "snap.active_tab = 'n2';");
    await page.locator('.ai-agent-hist-item[data-task-id="t-old"]').click();
    await expect(page.locator('.ai-agent-readonly')).toHaveCount(0);
    await expect(page.locator('[data-action="ai-agent-history-resume"]')).toBeVisible();

    await page.locator('[data-action="ai-agent-history-back"]').click();
    await expect(page.locator('.ai-agent-hist-item')).toHaveCount(2);
    await page.locator('[data-action="ai-agent-history-close"]').click();
    await expect(page.locator('.ai-agent-history')).toHaveCount(0);
  });

  test('打开标签可见该标签进行过的 agent 任务', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      agentTasks: [
        { taskId: 't-n1', goal: '比价', tabId: 'n1', state: 'done', step: 4, createdAt: NOW },
        { taskId: 't-n2', goal: '订票', tabId: 'n2', state: 'interrupted', step: 2, createdAt: NOW },
      ],
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-mode [data-mode="task"]').click();
    await expect.poll(async () => lastCall(page, 'ai_agent_tasks')).toEqual({ tabId: 'n1' });
    await expect(page.locator('.ai-agent-recent')).toContainText('比价');
    await expect(page.locator('.ai-agent-recent')).toContainText('完成');

    await h.pushSnapshot(page, "snap.active_tab = 'n2';");
    await expect(page.locator('.ai-agent-recent')).toContainText('订票');
    await expect(page.locator('.ai-agent-recent')).toContainText('已中断');
  });

  test('非绑定标签不暴露运行任务的确认卡片与停止操作', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '等待确认');
    await page.locator('[data-action="ai-agent-run"]').click();
    await emit(page, 'agent-confirm', {
      taskId: 't-test', step: 1, action: 'click', ref: 'e9', name: '删除',
      reason: '删除类操作', thought: '',
    });
    await expect(page.locator('.ai-agent-confirm')).toBeVisible();

    await h.pushSnapshot(page, "snap.active_tab = 'n2';");
    await expect(page.locator('.ai-agent-confirm')).toHaveCount(0);
    await expect(page.locator('[data-action="ai-agent-stop"]')).toHaveCount(0);
    await expect(page.locator('.ai-agent-history')).toHaveCount(0);

    await h.pushSnapshot(page, "snap.active_tab = 'n1';");
    await expect(page.locator('.ai-agent-confirm')).toBeVisible();
    await expect(page.locator('[data-action="ai-agent-stop"]')).toBeVisible();
  });

  test('开始失败时回显错误且退出运行态', async ({ page }) => {
    await openAgentPanel(page, { ai: AI_ON, aiAgentError: '已有任务在运行，请先停止' });
    await page.fill('#ai-agent-goal', '继续');
    await page.locator('[data-action="ai-agent-run"]').click();
    await expect(page.locator('.ai-agent-err')).toContainText('已有任务在运行');
    await expect(page.locator('[data-action="ai-agent-run"]')).toBeVisible();
    await expect.poll(async () => callsOf(page, 'ai_agent_start')).toHaveLength(1);
  });

  test('拖动面板左边缘调整宽度并同步布局', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON });
    await page.locator('[data-action="open-ai-panel"]').click();
    const handle = page.locator('#ai-resizer');
    await expect(handle).toBeVisible();
    const box = await handle.boundingBox();
    const cx = box.x + box.width / 2;
    const cy = box.y + 120;
    await page.mouse.move(cx, cy);
    await page.mouse.down();
    await page.mouse.move(cx - 140, cy, { steps: 6 });
    await page.mouse.up();
    const w = await page.evaluate(() =>
      parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--ai-panel-w'))
    );
    expect(w).toBeGreaterThan(500);
    await expect.poll(async () => lastCall(page, 'set_ai_panel')).toEqual({ open: true, width: w });
  });

  test('任务输入区固定在面板底部，结果可选中', async ({ page }) => {
    await openAgentPanel(page);
    const panel = await page.locator('#ai-panel').boundingBox();
    const goal = await page.locator('.ai-agent-goal').boundingBox();
    expect(goal.y + goal.height).toBeGreaterThan(panel.height - 30);
    const selectable = await page.locator('.ai-agent-scroll').evaluate((el) => getComputedStyle(el).userSelect);
    expect(selectable).toBe('text');
  });

  test('任务结果 Markdown 渲染与一键复制原文', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '汇总价格');
    await page.locator('[data-action="ai-agent-run"]').click();
    const summary = '## 结果\n- **最低价**：`¥29`\n- 已加入购物车';
    await emit(page, 'agent-state', { taskId: 't-test', state: 'done', step: 2, summary });
    const md = page.locator('.ai-agent-summary .ai-md');
    await expect(md.locator('h4')).toContainText('结果');
    await expect(md.locator('ul li')).toHaveCount(2);
    await expect(md.locator('strong')).toContainText('最低价');
    await expect(md.locator('code')).toContainText('¥29');
    await page.evaluate(() => {
      window.__copied = '';
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (t) => { window.__copied = t; } },
      });
    });
    await page.locator('[data-action="ai-agent-copy"]').click();
    await expect.poll(() => page.evaluate(() => window.__copied)).toBe(summary);
  });

  test('任务结果里的 Markdown 表格按表格渲染', async ({ page }) => {
    await openAgentPanel(page);
    await page.fill('#ai-agent-goal', '跨站对比');
    await page.locator('[data-action="ai-agent-run"]').click();
    const summary = [
      '**对比结论**',
      '',
      '| 标签 | 地址 | 页面标题 | 正文首句 |',
      '|---|---|---|---|',
      '| t1 | https://example.com/ | Example Domain | 该域名仅用于文档 |',
      '| t2 | https://example.org/ | Example Domain | 同上 |',
      '',
      '- 标题完全相同',
    ].join('\n');
    await emit(page, 'agent-state', { taskId: 't-test', state: 'done', step: 2, summary });

    const md = page.locator('.ai-agent-summary .ai-md');
    // 表格渲染成真表格：表头 4 列、2 行数据，不再出现原始 |---| 分隔行
    await expect(md.locator('table.ai-md-table')).toHaveCount(1);
    await expect(md.locator('thead th')).toHaveCount(4);
    await expect(md.locator('tbody tr')).toHaveCount(2);
    await expect(md.locator('tbody td').first()).toHaveText('t1');
    await expect(md).not.toContainText('|---|');
    // 表格后的列表照常渲染
    await expect(md.locator('ul li')).toHaveCount(1);
  });
});
