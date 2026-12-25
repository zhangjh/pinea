const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, emit, callsOf, lastCall, invocationCount } = h;

function preloads(page) {
  return callsOf(page, 'preload_tab');
}

test.describe('冷标签交互', () => {
  test('恢复期间显示骨架屏，文档就绪后撤下', async ({ page }) => {
    const s = makeSnapshot();
    // n3 是冷标签，正在恢复（点击后页面还没画出来）
    s.groups[0].nodes[2].loading = true;
    s.active_tab = 'n3';
    await boot(page, s);
    await expect(page.locator('#stage-skeleton')).toBeVisible();

    const done = makeSnapshot();
    done.active_tab = 'n3';
    await emit(page, 'state-changed', done);
    await expect(page.locator('#stage-skeleton')).toBeHidden();
  });

  test('悬停冷标签约 300ms 后预加载', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row.state-cold[data-id="n3"]').hover();
    await expect.poll(async () => (await preloads(page)).length).toBe(1);
    expect(await lastCall(page, 'preload_tab')).toEqual({ id: 'n3' });
  });

  test('同一标签只预加载一次，离开后再悬停不重复请求', async ({ page }) => {
    await boot(page);
    const row = page.locator('.tab-row.state-cold[data-id="n3"]');
    await row.hover();
    await expect.poll(async () => (await preloads(page)).length).toBe(1);

    await page.locator('#topbar').hover();
    await page.waitForTimeout(420);
    await row.hover();
    await page.waitForTimeout(420);
    expect(await invocationCount(page, 'preload_tab')).toBe(1);
  });

  test('预加载过的标签打开后重新冷存，可以再次预加载', async ({ page }) => {
    await boot(page);
    const row = page.locator('.tab-row.state-cold[data-id="n3"]');
    await row.hover();
    await expect.poll(async () => (await preloads(page)).length).toBe(1);

    await row.click();
    await page.locator('#topbar').hover();
    // 模拟 GC 把它重新冷存（节点状态回到 cold）
    await emit(page, 'state-changed', makeSnapshot());
    await row.hover();
    await expect.poll(async () => (await preloads(page)).length).toBe(2);
  });

  test('已加载标签达到上限时不预加载', async ({ page }) => {
    const s = makeSnapshot();
    s.budget.loaded = s.budget.cap;
    await boot(page, s);
    await page.locator('.tab-row.state-cold[data-id="n3"]').hover();
    await page.waitForTimeout(420);
    expect(await invocationCount(page, 'preload_tab')).toBe(0);
  });

  test('归档标签不预加载', async ({ page }) => {
    const s = makeSnapshot();
    s.groups[2].collapsed = false;
    await boot(page, s);
    await page.locator('.tab-row.state-archived[data-id="n5"]').hover();
    await page.waitForTimeout(420);
    expect(await invocationCount(page, 'preload_tab')).toBe(0);
  });
});
