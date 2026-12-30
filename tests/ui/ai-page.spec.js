const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, callsOf, pushSnapshot, emit, settle, makeSnapshot } = h;

const AI_ON = {
  enabled: true,
  key_configured: true,
  context_enabled: true,
  model: 'gpt-4o-mini',
};

const PAGE_CTX = {
  url: 'https://example.com/terms',
  title: '服务条款',
  lang: 'zh-CN',
  blocks: [
    { id: 'p1', kind: 'h1', text: '服务条款' },
    { id: 'p2', kind: 'p', text: '自动续费条款：到期前 24 小时可取消，逾期按原价续费。' },
    { id: 'p3', kind: 'p', text: '违约金为订单金额的 20%。' },
  ],
  selection: '',
  truncated: false,
};

const TABLES = [
  {
    id: 't1',
    caption: '价格表',
    rows: [
      ['名称', '价格'],
      ['基础版', '10'],
      ['专业版', '20'],
    ],
    truncated: false,
  },
];

test.describe('AI 页面理解面板（P1-3 Page Copilot 最小版）', () => {
  test('顶栏按钮打开/关闭右侧面板并同步布局', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON, pageCtx: PAGE_CTX });
    await page.locator('[data-action="open-ai-panel"]').click();

    const panel = page.locator('#ai-panel');
    await expect(panel).toBeVisible();
    await expect(page.locator('body')).toHaveClass(/ai-panel-open/);
    await expect(page.locator('#ai-panel-page')).toHaveText('Example Domain');
    await expect(page.locator('#ai-messages')).toContainText('就当前页提问');
    await expect(page.locator('#ai-quick .ai-quick-btn')).toHaveCount(3);
    await expect(page.locator('#btn-ai-panel')).toHaveClass(/on/);
    await expect.poll(async () => lastCall(page, 'set_ai_panel')).toEqual({ open: true });

    await page.locator('[data-action="close-ai-panel"]').click();
    await expect(panel).toBeHidden();
    await expect(page.locator('body')).not.toHaveClass(/ai-panel-open/);
    await expect.poll(async () => callsOf(page, 'set_ai_panel')).toEqual([
      { cmd: 'set_ai_panel', args: { open: true } },
      { cmd: 'set_ai_panel', args: { open: false } },
    ]);
  });

  test('快捷键切换面板，配置浮层打开时面板保持', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON, pageCtx: PAGE_CTX });
    await page.keyboard.press('Control+Shift+a');
    await expect(page.locator('#ai-panel')).toBeVisible();

    await page.locator('#ai-panel [data-action="open-ai"]').click();
    await expect(page.locator('#ai-sheet')).toBeVisible();
    await page.locator('#ai-sheet [data-close-overlay]').click();
    await expect(page.locator('#ai-sheet')).toHaveCount(0);
    await expect(page.locator('#ai-panel')).toBeVisible();

    await page.keyboard.press('Control+Shift+a');
    await expect(page.locator('#ai-panel')).toBeHidden();
  });

  test('未配置时给出设置引导且不发起请求', async ({ page }) => {
    await boot(page, makeSnapshot(), { pageCtx: PAGE_CTX });
    await page.locator('[data-action="open-ai-panel"]').click();
    await expect(page.locator('#ai-context')).toContainText('尚未启用 AI 或未配置 API Key');
    await expect(page.locator('#ai-messages')).toContainText('先完成 AI 配置');

    await page.locator('#ai-input').fill('自动续费条款在哪？');
    await page.locator('#ai-input').press('Enter');
    await expect(page.locator('#ai-messages')).toContainText('尚未启用 AI 或未配置 API Key');
    await expect(page.locator('#ai-messages')).toContainText('自动续费条款在哪？');
    expect(await callsOf(page, 'ai_chat')).toEqual([]);

    await page.locator('#ai-context [data-action="open-ai"]').click();
    await expect(page.locator('#ai-sheet')).toBeVisible();
  });

  test('当前页问答：流式回答、引用段落可跳转、token 用量展示', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      pageCtx: PAGE_CTX,
      aiPageChunks: ['自动续费条款见 ', '[p2]', '，违约金为 ', '[p3]', '。'],
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-input').fill('自动续费条款在哪？');
    await page.locator('#ai-input').press('Enter');

    const msgs = page.locator('#ai-messages');
    await expect(msgs.locator('.ai-msg.user')).toContainText('自动续费条款在哪？');
    await expect(msgs.locator('.ai-msg.assistant')).toContainText('自动续费条款见');
    const cites = msgs.locator('.ai-msg.assistant .ai-cite');
    await expect(cites).toHaveCount(2);
    await expect(cites.nth(0)).toHaveText('p2');
    await expect(cites.nth(1)).toHaveText('p3');
    await expect(msgs.locator('.ai-usage')).toContainText('输入 12 / 输出 5 tokens');
    await expect(page.locator('#ai-ctx-text')).toContainText('已读取 3 段');

    expect(await lastCall(page, 'ai_page_extract')).toEqual({ tabId: 'n1' });
    const chat = await lastCall(page, 'ai_chat');
    expect(chat.feature).toBe('page_qa');
    expect(chat.messages[0].role).toBe('system');
    expect(chat.messages[0].content).toContain('页面标题：服务条款');
    expect(chat.messages[0].content).toContain('[p2] 自动续费条款');
    expect(chat.messages[chat.messages.length - 1]).toEqual({
      role: 'user',
      content: '自动续费条款在哪？',
    });

    await cites.nth(0).click();
    await expect.poll(async () => lastCall(page, 'ai_page_reveal')).toEqual({
      tabId: 'n1',
      blockId: 'p2',
    });
  });

  test('总结本页与翻译本页：请求带页面上下文且按页面语言定翻译方向', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      pageCtx: PAGE_CTX,
      aiPageChunks: ['要点 [p2]。'],
    });
    await page.locator('[data-action="open-ai-panel"]').click();

    await page.locator('#ai-quick [data-kind="summary"]').click();
    await expect(page.locator('#ai-messages .ai-msg.assistant')).toContainText('要点');
    let chat = await lastCall(page, 'ai_chat');
    expect(chat.feature).toBe('page_summary');
    expect(chat.messages[0].content).toContain('请总结当前页面');
    expect(chat.messages[0].content).toContain('[p3] 违约金为订单金额的 20%。');
    expect(chat.messages[chat.messages.length - 1].content).toBe('请总结当前页面。');
    await expect(page.locator('#ai-messages .ai-msg.user').last()).toHaveText('总结本页');

    await page.locator('#ai-quick [data-kind="translate"]').click();
    await expect.poll(async () => (await lastCall(page, 'ai_chat')).feature).toBe('page_translate');
    chat = await lastCall(page, 'ai_chat');
    // 中文页面 → 翻译成英文
    expect(chat.messages[0].content).toContain('翻译成英文');
    expect(chat.messages[0].content).toContain('[p2] 自动续费条款');
    await expect(page.locator('#ai-messages .ai-msg.user').last()).toHaveText('翻译本页');
  });

  test('表格提取：预览、复制 CSV、导出 CSV', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON, pageCtx: PAGE_CTX, pageTables: TABLES });
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (t) => { window.__copied = t; } },
      });
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-quick [data-kind="tables"]').click();

    const card = page.locator('.ai-table-card');
    await expect(card).toBeVisible();
    await expect(card.locator('.ai-table-name')).toHaveText('价格表');
    await expect(card.locator('.ai-table-dim')).toHaveText('3 行 × 2 列');
    await expect(card.locator('tbody')).toContainText('基础版');
    await expect(card.locator('tbody')).toContainText('20');
    await expect.poll(async () => lastCall(page, 'ai_page_tables')).toEqual({ tabId: 'n1' });

    await card.locator('[data-action="ai-copy-table"]').click();
    await expect.poll(async () => page.evaluate(() => window.__copied)).toBe(
      '名称,价格\r\n基础版,10\r\n专业版,20'
    );

    await card.locator('[data-action="ai-export-table"]').click();
    await expect.poll(async () => lastCall(page, 'ai_export_table')).toEqual({
      tabId: 'n1',
      tableId: 't1',
    });
    await expect(page.locator('#toasts')).toContainText('/tmp/pinea-table-t1.csv');
  });

  test('表格提取：没有表格时给出提示', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON, pageCtx: PAGE_CTX, pageTables: [] });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-quick [data-kind="tables"]').click();
    await expect(page.locator('#ai-messages')).toContainText('当前页面没有可见表格');
  });

  test('划词快捷动作：解释带页面上下文，翻译只发选中文本', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      pageCtx: PAGE_CTX,
      aiPageChunks: ['解释结果 [p2]。'],
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('[data-action="close-ai-panel"]').click();
    await expect(page.locator('#ai-panel')).toBeHidden();

    await emit(page, 'ai-action', { action: 'explain', text: '自动续费', tabId: 'n1' });
    await expect(page.locator('#ai-panel')).toBeVisible();
    await expect(page.locator('#ai-messages .ai-msg.user')).toContainText('【解释】自动续费');
    await expect(page.locator('#ai-messages .ai-msg.assistant')).toContainText('解释结果');
    let chat = await lastCall(page, 'ai_chat');
    expect(chat.feature).toBe('sel_explain');
    expect(chat.messages[0].content).toContain('请解释用户选中的术语或片段');
    expect(chat.messages[0].content).toContain('[p2] 自动续费条款');
    expect(chat.messages[chat.messages.length - 1].content).toContain('选中的文本：\n自动续费');

    await emit(page, 'ai-action', { action: 'translate', text: 'Automatic renewal', tabId: 'n1' });
    await expect(page.locator('#ai-messages .ai-msg.user').last()).toContainText('【翻译】Automatic renewal');
    await expect.poll(async () => (await lastCall(page, 'ai_chat')).feature).toBe('sel_translate');
    chat = await lastCall(page, 'ai_chat');
    expect(chat.messages).toHaveLength(2);
    expect(chat.messages[0].content).toContain('专业翻译');
    expect(chat.messages[1]).toEqual({ role: 'user', content: 'Automatic renewal' });

    await emit(page, 'ai-action', { action: 'summarize', text: '一段文字', tabId: 'n1' });
    await expect.poll(async () => (await lastCall(page, 'ai_chat')).feature).toBe('sel_summarize');
    await emit(page, 'ai-action', { action: 'extract', text: '金额 100 元', tabId: 'n1' });
    await expect.poll(async () => (await lastCall(page, 'ai_chat')).feature).toBe('sel_extract');
  });

  test('关闭页面上下文后不发请求，表格也拒绝', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: { ...AI_ON, context_enabled: false },
      pageCtx: PAGE_CTX,
      pageTables: TABLES,
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await expect(page.locator('#ai-context')).toContainText('已在 AI 设置中关闭页面上下文');

    await page.locator('#ai-input').fill('自动续费条款在哪？');
    await page.locator('#ai-input').press('Enter');
    await expect(page.locator('#ai-messages')).toContainText('已在 AI 设置中关闭页面上下文');
    expect(await callsOf(page, 'ai_chat')).toEqual([]);

    await page.locator('#ai-quick [data-kind="tables"]').click();
    await expect(page.locator('#ai-messages')).toContainText('已在 AI 设置中关闭页面上下文');
  });

  test('切换标签后清空对话并更新页面标题', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      pageCtx: PAGE_CTX,
      aiPageChunks: ['回答 [p1]'],
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-input').fill('问题');
    await page.locator('#ai-input').press('Enter');
    await expect(page.locator('#ai-messages .ai-msg.assistant')).toContainText('回答');
    // 提取后页头改用页面实际标题（来自 ai_page_extract 的 title）。
    await expect(page.locator('#ai-panel-page')).toHaveText('服务条款');

    await pushSnapshot(page, `snap.active_tab = 'n2'`);
    await settle(page);
    await expect(page.locator('#ai-messages .ai-msg')).toHaveCount(0);
    await expect(page.locator('#ai-messages')).toContainText('就当前页提问');
    await expect(page.locator('#ai-panel-page')).toHaveText('Mozilla 开发者网络');
    await expect(page.locator('#ai-ctx-text')).toHaveText('将读取当前页正文作为上下文');
  });

  test('AI 配置浮层可关闭页面上下文并随保存提交', async ({ page }) => {
    await boot(page, makeSnapshot(), { ai: AI_ON });
    await page.locator('[data-action="open-ai"]').click();
    await expect(page.locator('#set-ai-context')).toHaveValue('1');
    await page.locator('#set-ai-context').selectOption('0');
    await page.locator('[data-action="ai-save-config"]').click();
    await expect.poll(async () => (await lastCall(page, 'ai_save_config')).patch.contextEnabled).toBe(
      false
    );
  });

  test('回答按 Markdown 渲染并保留 [pN] 引用', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      ai: AI_ON,
      pageCtx: PAGE_CTX,
      aiPageChunks: ['### 要点\n- **自动续费** [p2]\n- `违约金` 见 [p3]\n\n```js\nconsole.log(1);\n```'],
    });
    await page.locator('[data-action="open-ai-panel"]').click();
    await page.locator('#ai-input').fill('条款要点');
    await page.locator('#ai-input').press('Enter');
    const md = page.locator('#ai-messages .ai-msg.assistant .ai-md');
    await expect(md.locator('h5')).toContainText('要点');
    await expect(md.locator('ul li')).toHaveCount(2);
    await expect(md.locator('strong')).toContainText('自动续费');
    await expect(md.locator('li code')).toContainText('违约金');
    await expect(md.locator('.ai-md-pre')).toContainText('console.log(1)');
    await expect(md.locator('.ai-cite')).toHaveCount(2);
  });
});
