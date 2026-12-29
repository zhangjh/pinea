const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, callsOf } = h;

test.describe('AI 助手配置浮层（P1-1 BYOK 流式通道）', () => {
  test('顶栏 AI 按钮打开独立配置浮层与默认值', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-ai"]').click();

    await expect(page.locator('#ai-sheet')).toBeVisible();
    await expect(page.locator('#ai-sheet .sheet-head h2')).toHaveText('AI 助手');
    await expect(page.locator('#ai-sheet .sheet-head .sub')).toHaveText('自带 API Key');
    const card = page.locator('#s-ai-card');
    await expect(card).toBeVisible();
    await expect(card).toContainText('关闭后页面对话、总结、翻译、表格提取与划词均不可用');
    await expect(card).toContainText('经 DPAPI 加密保存在本机，不写入数据库明文、不进同步与日志');
    await expect(page.locator('#set-ai-enabled')).toHaveValue('0');
    await expect(page.locator('#set-ai-base-url')).toHaveValue('https://api.openai.com/v1');
    await expect(page.locator('#set-ai-model')).toHaveValue('gpt-4o-mini');
    await expect(page.locator('#set-ai-input-price')).toHaveCount(0);
    await expect(page.locator('#set-ai-budget')).toHaveCount(0);
    await expect(page.locator('#ai-key-state')).toHaveText('API Key 未配置');
    await expect(page.locator('#ai-clear-key')).toBeHidden();
    await expect(page.locator('#ai-usage')).toContainText('近 30 天：0 次调用');
    await expect(page.locator('#ai-usage')).not.toContainText('花费');
    await expect(page.locator('#ai-usage')).not.toContainText('预算');
    await expect(page.locator('#ai-test-output')).toBeHidden();
  });

  test('设置页不再包含 AI 卡片', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await expect(page.locator('#settings-sheet')).toBeVisible();
    await expect(page.locator('#s-ai-card')).toHaveCount(0);
    await expect(page.locator('#ai-sheet')).toHaveCount(0);
  });

  test('打开 AI 配置浮层读取 ai_status 并回填已保存配置', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: {
        enabled: true,
        base_url: 'https://api.deepseek.com/v1',
        model: 'deepseek-chat',
        key_configured: true,
        key_backend: 'keychain',
        calls: 3,
        prompt_tokens: 1200,
        completion_tokens: 300,
      },
    });
    await page.locator('[data-action="open-ai"]').click();

    await expect(page.locator('#set-ai-enabled')).toHaveValue('1');
    await expect(page.locator('#set-ai-base-url')).toHaveValue('https://api.deepseek.com/v1');
    await expect(page.locator('#set-ai-model')).toHaveValue('deepseek-chat');
    await expect(page.locator('#ai-key-state')).toContainText('系统钥匙串');
    await expect(page.locator('#s-ai-card')).toContainText(
      '保存在系统钥匙串，不写入数据库明文、不进同步与日志'
    );
    await expect(page.locator('#ai-clear-key')).toBeVisible();
    await expect(page.locator('#ai-usage')).toContainText('3 次调用');
    await expect(page.locator('#ai-usage')).toContainText('输入 1200 / 输出 300 tokens');
  });

  test('保存 AI 设置提交 ai_save_config 并保留新值', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-ai"]').click();
    await expect(page.locator('#ai-key-state')).toHaveText('API Key 未配置');

    await page.locator('#set-ai-enabled').selectOption('1');
    await page.locator('#set-ai-base-url').fill('https://api.deepseek.com/v1');
    await page.locator('#set-ai-model').fill('deepseek-chat');
    await page.locator('[data-action="ai-save-config"]').click();

    await expect.poll(async () => lastCall(page, 'ai_save_config')).toEqual({
      patch: {
        enabled: true,
        contextEnabled: true,
        baseUrl: 'https://api.deepseek.com/v1',
        model: 'deepseek-chat',
      },
    });
    await expect(page.locator('#set-ai-base-url')).toHaveValue('https://api.deepseek.com/v1');
    await expect(page.locator('#set-ai-enabled')).toHaveValue('1');
  });

  test('填写 API Key 后点保存 AI 设置会一并保存密钥，提示挂在浮层上方', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-ai"]').click();

    await page.locator('#set-ai-key').fill('sk-test-123');
    await page.locator('[data-action="ai-save-config"]').click();
    await expect.poll(async () => lastCall(page, 'ai_save_key')).toEqual({ key: 'sk-test-123' });
    await expect.poll(async () => callsOf(page, 'ai_save_config')).toHaveLength(1);
    await expect(page.locator('#set-ai-key')).toHaveValue('');
    await expect(page.locator('#ai-key-state')).toContainText('API Key 已保存');
    await expect(page.locator('#ai-clear-key')).toBeVisible();
    // 浮层打开时 toast 走 #toast-layer（高于遮罩），侧栏不再渲染重复节点。
    await expect(page.locator('#toast-layer .toast').last()).toContainText('AI 设置已保存');
    await expect(page.locator('#toasts .toast')).toHaveCount(0);

    await page.locator('#ai-clear-key').click();
    await expect.poll(async () => callsOf(page, 'ai_clear_key')).toHaveLength(1);
    await expect(page.locator('#ai-key-state')).toHaveText('API Key 未配置');
    await expect(page.locator('#ai-clear-key')).toBeHidden();
  });

  test('填写 API Key 后点测试连接只临时测试，不保存 Key 与配置', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-ai"]').click();
    await expect(page.locator('#ai-key-state')).toHaveText('API Key 未配置');

    await page.locator('#set-ai-base-url').fill('https://api.deepseek.com/v1');
    await page.locator('#set-ai-model').fill('deepseek-chat');
    await page.locator('#set-ai-key').fill('sk-typed-456');
    await page.locator('[data-action="ai-test"]').click();
    await expect.poll(async () => lastCall(page, 'ai_test_connection')).toEqual({
      streamId: expect.any(String),
      key: 'sk-typed-456',
      baseUrl: 'https://api.deepseek.com/v1',
      model: 'deepseek-chat',
    });
    await expect(page.locator('#ai-test-output')).toHaveText('连接正常。');
    expect(await callsOf(page, 'ai_chat')).toEqual([]);
    expect(await callsOf(page, 'ai_save_key')).toEqual([]);
    expect(await callsOf(page, 'ai_save_config')).toEqual([]);
    // 输入框与状态保持不变，只有点保存才落库。
    await expect(page.locator('#set-ai-key')).toHaveValue('sk-typed-456');
    await expect(page.locator('#set-ai-base-url')).toHaveValue('https://api.deepseek.com/v1');
    await expect(page.locator('#set-ai-model')).toHaveValue('deepseek-chat');
    await expect(page.locator('#ai-key-state')).toHaveText('API Key 未配置');

    await page.locator('[data-action="ai-save-config"]').click();
    await expect.poll(async () => lastCall(page, 'ai_save_key')).toEqual({ key: 'sk-typed-456' });
    await expect.poll(async () => lastCall(page, 'ai_save_config')).toEqual({
      patch: {
        enabled: false,
        contextEnabled: true,
        baseUrl: 'https://api.deepseek.com/v1',
        model: 'deepseek-chat',
      },
    });
    await expect(page.locator('#set-ai-key')).toHaveValue('');
    await expect(page.locator('#ai-key-state')).toContainText('API Key 已保存');
  });

  test('未配置 Key 且输入为空时测试连接提示先填写且不发请求', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-ai"]').click();
    await page.locator('[data-action="ai-test"]').click();
    await expect(page.locator('#toast-layer .toast').last()).toContainText('请先填写 API Key');
    expect(await callsOf(page, 'ai_chat')).toEqual([]);
    expect(await callsOf(page, 'ai_test_connection')).toEqual([]);
    expect(await callsOf(page, 'ai_save_key')).toEqual([]);
  });

  test('读取密钥失败时状态区显示错误原因而非「未配置」', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: { key_configured: false, key_error: 'DPAPI 解密失败: 拒绝访问' },
    });
    await page.locator('[data-action="open-ai"]').click();
    await expect(page.locator('#ai-key-state')).toContainText('读取 API Key 失败：DPAPI 解密失败');
  });

  test('测试连接流式累积输出并刷新用量', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: { enabled: true, key_configured: true },
      aiChunks: ['连接', '正常', '。'],
    });
    await page.locator('[data-action="open-ai"]').click();
    await expect(page.locator('#ai-key-state')).toContainText('API Key 已保存');

    await page.locator('[data-action="ai-test"]').click();
    await expect(page.locator('#ai-test-output')).toBeVisible();
    await expect(page.locator('#ai-test-output')).toHaveText('连接正常。');
    await expect(page.locator('#ai-usage')).toContainText('1 次调用');
    await expect(page.locator('.toast').last()).toContainText('输入 12 / 输出 5 tokens');
    await expect(page.locator('#ai-test-btn')).toBeEnabled();
    await expect(page.locator('#ai-test-btn')).toHaveText('测试连接');

    const call = await lastCall(page, 'ai_test_connection');
    expect(call).toEqual({
      streamId: expect.any(String),
      baseUrl: 'https://api.openai.com/v1',
      model: 'gpt-4o-mini',
    });
    expect(await callsOf(page, 'ai_chat')).toEqual([]);
  });

  test('测试连接失败提示错误且不显示输出', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: { enabled: true, key_configured: true },
      aiError: 'API Key 无效或已过期（401）：bad key',
    });
    await page.locator('[data-action="open-ai"]').click();
    await page.locator('[data-action="ai-test"]').click();

    await expect(page.locator('.toast').last()).toContainText('AI 连接失败');
    await expect(page.locator('#ai-test-output')).toBeHidden();
    await expect(page.locator('#ai-test-btn')).toBeEnabled();
  });

  test('服务端未返回用量时记 0 并提示未上报', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: { enabled: true, key_configured: true },
      aiChunks: ['连接正常'],
      aiUsage: { prompt_tokens: 0, completion_tokens: 0 },
    });
    await page.locator('[data-action="open-ai"]').click();
    await page.locator('[data-action="ai-test"]').click();
    await expect(page.locator('.toast').last()).toContainText('服务商未返回用量');
    await expect(page.locator('#ai-usage')).toContainText('1 次调用');
    await expect(page.locator('#ai-usage')).toContainText('输入 0 / 输出 0 tokens');
    await expect(page.locator('#ai-test-btn')).toBeEnabled();
  });

  test('忽略其他流的 ai-stream 增量', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      ai: { enabled: true, key_configured: true },
      aiChunks: ['A'],
    });
    await page.locator('[data-action="open-ai"]').click();
    await page.evaluate(() => window.__mock.emit('ai-stream', { stream_id: 'other', delta: 'X' }));
    await expect(page.locator('#ai-test-output')).toBeHidden();
  });
});
