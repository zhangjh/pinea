const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, emptySnapshot, lastCall, callsOf } = h;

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
    await expect(page.locator('#b-mem-card .b-card-title .extra')).toHaveText('上限 3072 MB');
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
    await expect(page.locator('#b-count-card .b-breakdown')).toContainText('刚恢复的标签 10 分钟内也不会被回收');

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

  test('内存超过上限时标注超限状态', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.total_mb = 3200;
    await openBudget(page, s);

    await expect(page.locator('#b-mem-card .b-card-title .extra')).toHaveText('已超上限 3072 MB');
    await expect(page.locator('#b-mem-card .b-note').first()).toContainText('已超过内存上限');
    await expect(page.locator('.budget-chip')).toHaveClass(/over/);
  });

  test('分组内存估算按已加载标签均摊', async ({ page }) => {
    await openBudget(page);

    const rows = page.locator('#b-group-card .b-split-row');
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText('默认分组');
    await expect(rows.nth(0)).toContainText('3 / 4 已加载');
    await expect(rows.nth(0)).toContainText('294 MB');
    await expect(rows.nth(1)).toContainText('研究');
    await expect(rows.nth(1)).toContainText('98 MB');
    await expect(page.locator('#b-group-card .b-note')).toContainText('相对参考');
  });

  test('无痕分组在普通工作区只显示估算与数量', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.group_mem = [
      { id: '__incognito__', name: '无痕标签', kind: 'incognito', tabs: 1, loaded: 1, est_mb: 98, incognito: true },
    ];
    await openBudget(page, s);

    const row = page.locator('#b-group-card .b-split-row').first();
    await expect(row.locator('.incognito-badge')).toHaveText('无痕');
    await expect(row).toContainText('无痕标签');
    await expect(row).toContainText('1 / 1 已加载');
    await expect(row).toContainText('98 MB');
  });

  test('没有已加载标签时分组估算显示空态', async ({ page }) => {
    await openBudget(page, emptySnapshot());
    await expect(page.locator('#b-group-card .b-empty')).toHaveText('当前没有已加载的标签页。');
  });

  test('点击冷存按钮调用 cold_tab', async ({ page }) => {
    await openBudget(page);
    await page.locator('.cold-mini[data-id="n2"]').click();
    expect(await lastCall(page, 'cold_tab')).toEqual({ id: 'n2' });
  });

  test('后台运行中的标签在已加载列表里同样标为活跃，与统计数字一致', async ({ page }) => {
    await openBudget(page);
    await expect(page.locator('#b-count-card .b-stat.live .n')).toHaveText('3');
    await expect(page.locator('#b-loaded-card .lr-sub', { hasText: '活跃' })).toHaveCount(3);
  });

  test('悬停预载的标签显示预载并计入标题', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.preloaded = 1;
    s.budget.loaded_tabs.push({
      id: 'n9', title: 'YouTube', domain: 'www.youtube.com', state: 'live',
      idle_secs: 790, root: false, root_reason: null, is_active: false,
      preloaded: true, incognito: false,
    });
    await openBudget(page, s);

    await expect(page.locator('#b-count-card .b-card-title')).toContainText('预载 1');
    const row = page.locator('#b-loaded-card .b-loaded-row', { hasText: 'YouTube' });
    await expect(row.locator('.lr-sub')).toContainText('预载');
  });

  test('本会话冷存列表展示被回收的标签', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.cold_tabs = [
      { id: 'n9', title: '百度一下，你就知道', domain: 'baidu.com', state: 'cold', idle_secs: 0, root: false, root_reason: null, is_active: false, incognito: false },
    ];
    await openBudget(page, s);

    const card = page.locator('#b-cold-card');
    await expect(card).toBeVisible();
    await expect(card.locator('.b-card-title')).toContainText('本会话冷存');
    await expect(card.locator('.lr-title')).toHaveText(['百度一下，你就知道']);
    await expect(card.locator('.lr-sub')).toContainText('已冷存');
  });

  test('没有会话冷存时不显示冷存卡片', async ({ page }) => {
    await openBudget(page);
    await expect(page.locator('#b-cold-card')).toBeHidden();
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

  test('缓存配额展示实测占用与上次清理时间', async ({ page }) => {
    await openBudget(page);
    const line = page.locator('#b-policy-card .b-breakdown');
    await expect(line).toContainText('实测占用 412 MB');
    await expect(line).toContainText('配额 1 GB');
    await expect(line).toContainText('上次清理');
    await expect(page.locator('#b-policy-card .b-note')).toHaveCount(0);
  });

  test('超出配额时标注超限并说明站点数据保留', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.cache_mb = 2100;
    await openBudget(page, s);
    const line = page.locator('#b-policy-card .b-breakdown');
    await expect(line).toContainText('实测占用 2100 MB');
    await expect(line).toContainText('已超限');
    await expect(page.locator('#b-policy-card .b-note')).toContainText('cookie、localStorage 等站点数据保留');
  });

  test('未具备清理能力的平台只统计占用', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.cache_supported = false;
    s.budget.cache_checked_at = 0;
    await openBudget(page, s);
    await expect(page.locator('#b-policy-card .b-breakdown')).toHaveText('正在统计站点缓存占用…');

    const s2 = makeSnapshot();
    s2.budget.cache_supported = false;
    s2.platform = 'linux';
    await openBudget(page, s2);
    await expect(page.locator('#b-policy-card .b-breakdown')).toContainText('此平台不支持主动清理');
  });

  test('budget 事件刷新实测缓存占用，不影响策略下拉框', async ({ page }) => {
    await openBudget(page);
    const next = makeSnapshot().budget;
    next.cache_mb = 980;
    next.cache_cleared_at = h.NOW - 30_000;
    await h.emit(page, 'budget', next);
    await expect(page.locator('#b-cache-usage')).toContainText('实测占用 980 MB');
    await expect(page.locator('#set-cache')).toHaveValue('1024');
  });

  test('macOS 跳过温存档：无温存设置项并说明原因', async ({ page }) => {
    const s = makeSnapshot();
    s.platform = 'macos';
    s.budget.reclaim_lag = true;
    s.budget.warm_supported = false;
    await openBudget(page, s);

    await expect(page.locator('#set-warm')).toHaveCount(0);
    await expect(page.locator('#b-policy-card .b-skip')).toHaveText('已跳过');
    await expect(page.locator('#b-count-card .b-breakdown')).toContainText('系统 WebKit 无温存冻结');
    await expect(page.locator('#b-count-card .b-breakdown')).toContainText('直接冷存');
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
