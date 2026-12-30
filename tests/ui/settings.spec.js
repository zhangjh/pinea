const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { makeSnapshot } = require('./fixtures');
const { boot, lastCall, callsOf, pushSnapshot } = h;

test.describe('设置页', () => {
  test('齿轮打开设置页，显示四档字号与搜索/历史选项', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    await expect(page.locator('#settings-sheet')).toBeVisible();
    await expect(page.locator('#settings-sheet .sheet-head h2')).toHaveText('设置');
    await expect(page.locator('#settings-sheet .sheet-head .sub')).toHaveText('Windows · WebView2');

    const opts = page.locator('#s-appearance-card .seg-opt');
    await expect(opts).toHaveCount(4);
    await expect(opts).toHaveText(['小14px', '标准16px', '大18px', '更大20px']);
    await expect(page.locator('.seg-opt[data-value="standard"]')).toHaveClass(/\bon\b/);
    await expect(page.locator('.seg-opt[data-value="standard"]')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('.seg-opt[data-value="large"]')).toHaveAttribute('aria-pressed', 'false');

    await expect(page.locator('#set-engine')).toHaveValue('bing');
    await expect(page.locator('#set-history-days')).toHaveValue('180');
  });

  test('关于页展示本机引擎版本', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-about-card');
    const row = card.locator('.b-set-row').filter({ hasText: '引擎' });
    await expect(row.locator('.sl')).toHaveText('引擎');
    await expect(row.locator('.sd')).toHaveText('WebView2 · Chromium 131.0.2903.112');
  });

  test('切换字号档位提交 update_settings 并同步高亮', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await page.locator('.seg-opt[data-value="large"]').click();

    expect(await lastCall(page, 'update_settings')).toEqual({ patch: { fontSize: 'large' } });
    await expect(page.locator('.seg-opt[data-value="large"]')).toHaveClass(/\bon\b/);
    await expect(page.locator('.seg-opt[data-value="large"]')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('.seg-opt[data-value="standard"]')).not.toHaveClass(/\bon\b/);
    await expect(page.locator('.seg-opt[data-value="standard"]')).toHaveAttribute('aria-pressed', 'false');
  });

  test('再次点击当前档位不重复提交', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await page.locator('.seg-opt[data-value="standard"]').click();
    expect(await callsOf(page, 'update_settings')).toEqual([]);
  });

  test('修改搜索引擎与历史保留', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    await page.locator('#set-engine').selectOption('duckduckgo');
    await expect.poll(async () => callsOf(page, 'update_settings')).toEqual([
      { cmd: 'update_settings', args: { patch: { searchEngine: 'duckduckgo' } } },
    ]);

    await page.locator('#set-history-days').selectOption('30');
    await expect
      .poll(async () => (await callsOf(page, 'update_settings')).map((c) => c.args.patch))
      .toEqual([{ searchEngine: 'duckduckgo' }, { historyDays: 30 }]);
  });

  test('广告与追踪拦截卡片：默认开启，切换开关与编辑放行站点', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-adblock-card');
    await expect(card.locator('.b-card-title')).toHaveText('广告与追踪拦截');
    await expect(page.locator('#set-adblock')).toHaveValue('1');
    await expect(page.locator('#set-adblock-allow')).toHaveValue('');

    await page.locator('#set-adblock').selectOption('0');
    await expect.poll(async () => callsOf(page, 'update_settings')).toEqual([
      { cmd: 'update_settings', args: { patch: { adblockEnabled: false } } },
    ]);
    await expect(page.locator('#set-adblock')).toHaveValue('0');

    await page.locator('#set-adblock-allow').fill('example.com\n  sub.example.org  \n');
    await page.locator('#set-adblock-allow').evaluate((el) => el.blur());
    await expect
      .poll(async () => (await callsOf(page, 'update_settings')).map((c) => c.args.patch))
      .toEqual([
        { adblockEnabled: false },
        { adblockAllowlist: ['example.com', 'sub.example.org'] },
      ]);
  });

  test('广告放行站点回显，状态推送同步开关', async ({ page }) => {
    const snap = makeSnapshot();
    snap.settings.adblock_enabled = true;
    snap.settings.adblock_allowlist = ['example.com'];
    await boot(page, snap);
    await page.locator('[data-action="open-settings"]').click();

    await expect(page.locator('#set-adblock-allow')).toHaveValue('example.com');
    await pushSnapshot(page, `snap.settings.adblock_enabled = false;`);
    await expect(page.locator('#set-adblock')).toHaveValue('0');
  });

  test('状态推送只同步表单值，不重建设置表单 DOM', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await page.evaluate(() => {
      window.__engEl = document.querySelector('#set-engine');
    });

    await pushSnapshot(page, `snap.settings.search_engine = 'baidu';`);
    const same = await page.evaluate(() => document.querySelector('#set-engine') === window.__engEl);
    expect(same).toBe(true);
    await expect(page.locator('#set-engine')).toHaveValue('baidu');
  });

  test('下载卡片：显示保存位置，更改目录、询问开关与恢复默认', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-download-card');
    await expect(card.locator('.b-card-title')).toHaveText('下载');
    await expect(page.locator('#set-download-dir')).toHaveText('C:\\Users\\me\\Downloads\\Pinea');
    await expect(page.locator('#reset-download-dir')).toBeHidden();
    await expect(page.locator('#set-download-ask')).toHaveValue('0');

    await card.locator('[data-action="pick-download-dir"]').click();
    await expect.poll(async () => callsOf(page, 'pick_download_dir')).toHaveLength(1);
    await expect(page.locator('#set-download-dir')).toHaveText('D:\\Files\\Downloads');
    await expect(page.locator('#reset-download-dir')).toBeVisible();

    await page.locator('#set-download-ask').selectOption('1');
    await expect
      .poll(async () => (await callsOf(page, 'update_settings')).map((c) => c.args.patch))
      .toEqual([{ downloadAsk: true }]);

    await page.locator('#reset-download-dir').click();
    await expect
      .poll(async () => (await callsOf(page, 'update_settings')).map((c) => c.args.patch))
      .toEqual([{ downloadAsk: true }, { downloadDir: '' }]);
    await expect(page.locator('#set-download-dir')).toHaveText('C:\\Users\\me\\Downloads\\Pinea');
    await expect(page.locator('#reset-download-dir')).toBeHidden();
  });

  test('数据清理卡片：默认保留登录态，勾选 Cookie 后提示并一次性提交四类清理', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: [{ id: 1, title: '示例', url: 'https://example.com/' }] });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-clean-card');
    await expect(card.locator('.b-card-title')).toHaveText('数据清理');
    await expect(card.locator('#clean-scope')).toHaveValue('all');
    await expect(card.locator('[data-clean="cache"]')).toBeChecked();
    await expect(card.locator('[data-clean="siteData"]')).not.toBeChecked();
    await expect(card.locator('[data-clean="history"]')).toBeChecked();
    await expect(card.locator('[data-clean="agentTasks"]')).toBeChecked();
    await expect(card.locator('#clean-warn')).toBeEmpty();

    await card.locator('[data-clean="siteData"]').check();
    await expect(card.locator('#clean-warn')).toContainText('将退出已登录站点');
    await card.locator('[data-action="data-clean-run"]').click();

    await expect.poll(async () => lastCall(page, 'clear_browsing_data')).toEqual({
      cache: true,
      siteData: true,
      history: true,
      agentTasks: true,
    });
    await expect(page.locator('.toast')).toContainText('已清理');
  });

  test('数据清理支持时间范围与单项勾选，未勾选项不提交', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    const card = page.locator('#s-clean-card');

    await card.locator('#clean-scope').selectOption('24h');
    await card.locator('[data-clean="cache"]').uncheck();
    await card.locator('[data-clean="history"]').uncheck();
    await card.locator('[data-clean="siteData"]').check();
    await card.locator('[data-clean="agentTasks"]').uncheck();
    await card.locator('[data-action="data-clean-run"]').click();

    await expect.poll(async () => lastCall(page, 'clear_browsing_data')).toEqual({
      cache: false,
      siteData: true,
      history: false,
      agentTasks: false,
      sinceMs: expect.any(Number),
    });
  });

  test('Escape 关闭设置页', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await expect(page.locator('#settings-sheet')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('#settings-sheet')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });

  test('默认浏览器卡片在未设默认时提交 set_default_browser', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-default-card');
    await expect(card.locator('.b-card-title')).toHaveText('默认浏览器');
    const btn = card.locator('[data-action="set-default-browser"]');
    await expect(btn).toHaveText('设为默认');

    await btn.click();
    await expect.poll(async () => callsOf(page, 'set_default_browser')).toHaveLength(1);
    await expect(card.locator('.b-card-title')).toHaveText('默认浏览器 待系统确认');
  });

  test('已是默认浏览器时只展示状态，不再提供设置按钮', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      defaultBrowser: { supported: true, isDefault: true, registered: true },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-default-card');
    await expect(card.locator('.b-card-title')).toHaveText('默认浏览器 已设为默认');
    await expect(card.locator('[data-action="set-default-browser"]')).toHaveCount(0);
  });

  test('平台不支持时说明原因且不给按钮', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      defaultBrowser: { supported: false, isDefault: false, registered: false },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-default-card');
    await expect(card.locator('.sl')).toHaveText('当前运行形式不支持');
    await expect(card.locator('[data-action="set-default-browser"]')).toHaveCount(0);
  });

  test('macOS 拷贝给出系统设置里的确认路径', async ({ page }) => {
    await boot(
      page,
      h.makeSnapshot({ platform: 'macos' }),
      { defaultBrowser: { supported: true, isDefault: false, registered: true } }
    );
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-default-card');
    await expect(card.locator('.b-note')).toContainText('系统可能弹一次确认框');
    await expect(card.locator('[data-action="set-default-browser"]')).toHaveText('设为默认');
  });
});
