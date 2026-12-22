const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, lastCall, callsOf } = h;

async function openBudget(page, snapshot) {
  await boot(page, snapshot);
  await page.locator('#mem-pill').click();
  await expect(page.locator('#budget-sheet')).toBeVisible();
}

test.describe('资源与预算页', () => {
  test('展示内存归账、标签状态与已加载标签', async ({ page }) => {
    await openBudget(page);

    await expect(page.locator('#budget-sheet .sheet-head h2')).toHaveText('资源与预算');
    await expect(page.locator('#budget-sheet .sheet-head .sub')).toHaveText('Windows · WebView2');

    await expect(page.locator('#b-mem-card .b-big')).toHaveText('512');
    const splits = page.locator('#b-mem-card .b-split-row');
    await expect(splits).toHaveCount(2);
    await expect(splits.nth(0)).toContainText('应用自身');
    await expect(splits.nth(0)).toContainText('120 MB · 5 个进程');
    await expect(splits.nth(1)).toContainText('标签页占用');
    await expect(splits.nth(1)).toContainText('392 MB · 2 个渲染进程');
    await expect(page.locator('#b-mem-card .b-breakdown')).toContainText('3.2%');
    await expect(page.locator('#b-mem-card .b-breakdown')).toContainText('7 个进程');

    await expect(page.locator('#b-count-card .b-card-title .extra')).toHaveText('已加载 4 / 7');
    await expect(page.locator('#b-count-card .b-stat .n')).toHaveText(['3', '1', '1', '1']);
    await expect(page.locator('#b-count-card .b-breakdown')).toContainText('隐藏 3 分钟温存，15 分钟冷存');

    const rows = page.locator('#b-loaded-card .b-loaded-row');
    await expect(rows).toHaveCount(4);
    await expect(page.locator('#b-loaded-card .lr-title')).toHaveText([
      'Example Domain',
      'Mozilla 开发者网络',
      'GitHub',
      'Rust 程序设计语言',
    ]);
    await expect(page.locator('#b-loaded-card .root-tag')).toHaveText(['当前标签', '固定标签']);
    await expect(rows.nth(1).locator('.lr-sub')).toContainText('温存 · 隐藏 2 分 25 秒');
    await expect(rows.nth(0).locator('.cold-mini')).toHaveCount(0);
    await expect(rows.nth(1).locator('.cold-mini')).toHaveCount(1);
    await expect(page.locator('#b-loaded-card .cold-mini')).toHaveCount(3);
  });

  test('点击冷存按钮调用 cold_tab', async ({ page }) => {
    await openBudget(page);
    await page.locator('.cold-mini[data-id="n2"]').click();
    expect(await lastCall(page, 'cold_tab')).toEqual({ id: 'n2' });
  });

  test('已加载标签上限步进与边界夹取', async ({ page }) => {
    await openBudget(page);
    await page.locator('[data-action="cap-inc"]').click();
    expect(await lastCall(page, 'update_settings')).toEqual({ patch: { loadedCap: 8 } });
    await expect(page.locator('.stepper .val')).toHaveText('8');

    await page.locator('[data-action="cap-dec"]').click();
    expect(await lastCall(page, 'update_settings')).toEqual({ patch: { loadedCap: 7 } });

    const atMax = makeSnapshot();
    atMax.budget.cap = 24;
    await openBudget(page, atMax);
    await page.locator('[data-action="cap-inc"]').click();
    expect(await lastCall(page, 'update_settings')).toEqual({ patch: { loadedCap: 24 } });

    const atMin = makeSnapshot();
    atMin.budget.cap = 2;
    await openBudget(page, atMin);
    await page.locator('[data-action="cap-dec"]').click();
    expect(await lastCall(page, 'update_settings')).toEqual({ patch: { loadedCap: 2 } });
  });

  test('回收策略下拉提交对应设置项', async ({ page }) => {
    await openBudget(page);
    await page.locator('#set-warm').selectOption('5');
    await expect.poll(async () => lastCall(page, 'update_settings')).toEqual({ patch: { warmMin: 5 } });
    await page.locator('#set-cold').selectOption('30');
    await expect.poll(async () => lastCall(page, 'update_settings')).toEqual({ patch: { coldMin: 30 } });
    await page.locator('#set-cache').selectOption('2048');
    await expect.poll(async () => lastCall(page, 'update_settings')).toEqual({ patch: { cacheQuotaMb: 2048 } });

    const patches = (await callsOf(page, 'update_settings')).map((c) => c.args.patch);
    expect(patches).toEqual([{ warmMin: 5 }, { coldMin: 30 }, { cacheQuotaMb: 2048 }]);
  });

  test('白名单站点添加与移除', async ({ page }) => {
    await openBudget(page);
    await expect(page.locator('.wl-chip')).toHaveCount(1);
    await expect(page.locator('.wl-chip')).toContainText('github.com');

    await page.locator('#wl-input').fill('docs.example.com');
    await page.locator('#wl-input').press('Enter');
    expect(await lastCall(page, 'add_whitelist')).toEqual({ domain: 'docs.example.com' });
    await expect(page.locator('.wl-chip')).toHaveCount(2);
    await expect(page.locator('.wl-chip').nth(1)).toContainText('docs.example.com');

    await page.locator('.wl-chip button[data-domain="github.com"]').click();
    expect(await lastCall(page, 'remove_whitelist')).toEqual({ domain: 'github.com' });
    await expect(page.locator('.wl-chip')).toHaveCount(1);
    await expect(page.locator('.wl-chip')).toContainText('docs.example.com');
  });

  test('macOS 平台文案与进程池回收滞后提示', async ({ page }) => {
    const s = makeSnapshot();
    s.platform = 'macos';
    s.budget.reclaim_lag = true;
    await openBudget(page, s);
    await expect(page.locator('#budget-sheet .sheet-head .sub')).toHaveText('macOS · 系统 WebKit');
    await expect(page.locator('#b-mem-card .b-note')).toContainText('回收有滞后');
  });

  test('Escape 关闭预算页', async ({ page }) => {
    await openBudget(page);
    await page.keyboard.press('Escape');
    await expect(page.locator('#budget-sheet')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });
});
