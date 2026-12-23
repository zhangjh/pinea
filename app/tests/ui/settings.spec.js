const { test, expect } = require('@playwright/test');
const h = require('./helpers');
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

  test('Escape 关闭设置页', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    await expect(page.locator('#settings-sheet')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('#settings-sheet')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });
});
