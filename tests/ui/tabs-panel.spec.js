const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, lastCall, callsOf } = h;

/** Collapsed sidebar: the topbar capsule takes over tab switching. */
function collapsedSnapshot() {
  const s = makeSnapshot();
  s.settings.sidebar_collapsed = true;
  return s;
}

test.describe('标签切换面板', () => {
  test('收起侧栏后点击顶栏胶囊打开面板，按分组展示并标出当前标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();

    await expect(page.locator('#tabs-panel')).toBeVisible();
    const labels = page.locator('#tabs-panel .list-label');
    await expect(labels).toHaveCount(3);
    await expect(labels.nth(0)).toContainText('固定');
    await expect(labels.nth(1)).toContainText('默认分组');
    await expect(labels.nth(2)).toContainText('研究');
    await expect(page.locator('#tabs-sub')).toHaveText('5 个标签');

    const picks = page.locator('#tabs-panel .tab-pick');
    await expect(picks).toHaveCount(5);
    await expect(page.locator('#tabs-panel .tab-pick.current')).toHaveAttribute('data-id', 'n1');
    await expect(page.locator('#tabs-panel .tab-pick.current .pick-cur')).toHaveText('当前');
    await expect(page.locator('#tabs-panel .tab-pick.sel')).toHaveAttribute('data-id', 'n1');
  });

  test('方向键选择后回车切换标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await expect(page.locator('#tabs-panel')).toBeVisible();

    await page.keyboard.press('ArrowDown');
    await expect(page.locator('#tabs-panel .tab-pick.sel')).toHaveAttribute('data-id', 'n2');
    await page.keyboard.press('Enter');

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('#tabs-panel')).toHaveCount(0);
    await expect(page.locator('#cap-title')).toHaveText('Mozilla 开发者网络');
  });

  test('点击列表项切换标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await page.locator('#tabs-panel .tab-pick[data-id="n3"] .li-title').click();

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n3' });
    await expect(page.locator('#tabs-panel')).toHaveCount(0);
    await expect(page.locator('#cap-title')).toHaveText('维基百科');
  });

  test('收起侧栏后可在垂直面板关闭当前工作区标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await expect(page.locator('#tabs-panel .tab-pick')).toHaveCount(5);

    await page.locator('#tabs-panel .tab-pick[data-id="n3"] .tab-close').click();

    expect(await lastCall(page, 'close_tab')).toEqual({ id: 'n3' });
    expect(await callsOf(page, 'activate_tab')).toEqual([]);
    await expect(page.locator('#tabs-panel')).toBeVisible();
    await expect(page.locator('#tabs-panel .tab-pick')).toHaveCount(4);
    await expect(page.locator('#tabs-panel .tab-pick[data-id="n3"]')).toHaveCount(0);
    await expect(page.locator('#tabs-sub')).toHaveText('4 个标签');
  });

  test('鼠标移入标签行显示高亮与关闭按钮', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    const row = page.locator('#tabs-panel .tab-pick[data-id="n3"]');
    await expect(row.locator('.tab-close')).toHaveCSS('opacity', '0');

    await row.hover();
    await expect(row.locator('.tab-close')).toHaveCSS('opacity', '1');
    await expect(row.locator('.li-meta')).toBeHidden();

    await page.mouse.move(900, 620);
    await expect(row.locator('.tab-close')).toHaveCSS('opacity', '0');
  });

  test('垂直面板支持右键菜单关闭标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await page.locator('#tabs-panel .tab-pick[data-id="n2"]').click({ button: 'right' });
    await page.locator('.ctx-menu .ctx-item', { hasText: '关闭标签页' }).click();

    expect(await lastCall(page, 'close_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('#tabs-panel .tab-pick')).toHaveCount(4);
  });

  test('垂直面板方向键选择后按退格关闭标签', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await page.keyboard.press('ArrowDown');
    await expect(page.locator('#tabs-panel .tab-pick.sel')).toHaveAttribute('data-id', 'n2');
    await page.keyboard.press('Backspace');

    expect(await lastCall(page, 'close_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('#tabs-panel .tab-pick')).toHaveCount(4);
  });

  test('展开态可通过地址栏快速查找「切换标签页」打开面板', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('切换标签');
    await page.locator('#omni-list .list-item', { hasText: '从列表选择要切换的标签' }).click();

    await expect(page.locator('#tabs-panel')).toBeVisible();
    await expect(page.locator('#tabs-panel .tab-pick')).toHaveCount(5);
    // Active tab selection happens on click too.
    await page.locator('#tabs-panel .tab-pick[data-id="n2"] .li-title').click();
    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n2');
  });

  test('Ctrl+Tab / Ctrl+Shift+Tab 循环切换', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+Tab');
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n2');
    await page.keyboard.press('Control+Shift+Tab');
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n1');

    const calls = (await callsOf(page, 'activate_tab')).map((c) => c.args.id);
    expect(calls).toEqual(['n2', 'n1']);
  });

  test('没有标签时展示空态', async ({ page }) => {
    await boot(page, h.emptySnapshot({ settings: { ...makeSnapshot().settings, sidebar_collapsed: true } }));
    await page.locator('#tab-capsule').click();
    await expect(page.locator('#tabs-panel .pal-empty')).toHaveText('还没有打开的标签页');
    await expect(page.locator('#tabs-sub')).toHaveText('0 个标签');
  });

  test('Escape 关闭面板', async ({ page }) => {
    await boot(page, collapsedSnapshot());
    await page.locator('#tab-capsule').click();
    await expect(page.locator('#tabs-panel')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('#tabs-panel')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });
});
