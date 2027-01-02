const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, node, lastCall, pushSnapshot } = h;

test.describe('启动与侧栏', () => {
  test('渲染工作区、固定区、分组、活动标签与预算摘要', async ({ page }) => {
    await boot(page);

    await expect(page.locator('.ws-pill .ws-name')).toHaveText('工作');
    await expect(page.locator('.ws-pill .ws-count')).toHaveText('4');
    await expect(page.locator('.pinned-grid .pin-tile')).toHaveCount(1);

    const groups = page.locator('.group');
    await expect(groups).toHaveCount(3);
    await expect(page.locator('.group[data-group-id="g-inbox"] .group-name')).toHaveText('默认分组');
    await expect(page.locator('.group[data-group-id="g-research"] .group-name')).toHaveText('研究');
    await expect(page.locator('.group[data-group-id="g-archive"] .group-name')).toHaveText('已归档');
    await expect(page.locator('.group[data-group-id="g-archive"]')).toHaveClass(/collapsed/);

    const active = page.locator('.tab-row.active');
    await expect(active).toHaveCount(1);
    await expect(active).toHaveAttribute('data-id', 'n1');
    await expect(active).toHaveClass(/state-live/);
    await expect(page.locator('.tab-row[data-id="n2"]')).toHaveClass(/state-warm/);
    await expect(page.locator('.tab-row[data-id="n3"]')).toHaveClass(/state-cold/);

    await expect(page.locator('.budget-chip .chip-mem')).toHaveText('512 MB');
    await expect(page.locator('.budget-chip .chip-load')).toHaveText('4 / 7 已加载');
    await expect(page.locator('.budget-chip .chip-sub')).toHaveText('活跃 3 · 温存 1 · 冷存 1 · 归档 1');
    await expect(page.locator('#mem-pill .mem-text')).toHaveText('512 MB');

    await expect(page.locator('#addr')).toHaveValue('https://example.com/');
    await expect(page.locator('#omni-lead')).toHaveClass(/secure/);
    await expect(page.locator('#cap-title')).toHaveText('Example Domain');
    await expect(page.locator('#cap-count')).toHaveText('5');
    await expect(page.locator('#btn-back')).toBeEnabled();
    await expect(page.locator('#btn-fwd')).toBeDisabled();
    await expect(page.locator('#btn-reload')).toBeEnabled();
  });

  test('有活动标签时起始页隐藏；无活动标签时展示起始页', async ({ page }) => {
    await boot(page);
    await expect(page.locator('#startpage')).toHaveClass(/hidden/);

    await boot(page, h.emptySnapshot());
    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);
    await expect(page.locator('#startpage .sp-greet')).toContainText('。');
    await expect(page.locator('#addr')).toHaveValue('');
    await expect(page.locator('#btn-back')).toBeDisabled();
  });

  test('分组活跃计数只算活跃标签，不含温存与预载', async ({ page }) => {
    const s = makeSnapshot();
    s.groups[0].nodes.push(node({ id: 'n6', state: 'preload', title: '预载页', url: 'https://pre.example/' }));
    await boot(page, s);
    await expect(page.locator('.group[data-group-id="g-inbox"] .group-live')).toHaveText('1');
    await expect(page.locator('.tab-row[data-id="n6"]')).toHaveClass(/state-preload/);
  });

  test('点击标签切换活动标签并调用 activate_tab', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n2"] .tab-title').click();

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n2');
    await expect(page.locator('#addr')).toHaveValue('https://developer.mozilla.org/');
    await expect(page.locator('#cap-title')).toHaveText('Mozilla 开发者网络');
  });

  test('关闭标签调用 close_tab 并更新分组与最近关闭', async ({ page }) => {
    await boot(page);
    await expect(page.locator('.recent-closed .rc-row')).toHaveCount(1);

    await page.locator('.tab-row[data-id="n3"] .tab-close').click();

    expect(await lastCall(page, 'close_tab')).toEqual({ id: 'n3' });
    await expect(page.locator('.group[data-group-id="g-inbox"] .tab-row')).toHaveCount(2);
    await expect(page.locator('.tab-row[data-id="n3"]')).toHaveCount(0);
    await expect(page.locator('.recent-closed .rc-row')).toHaveCount(2);
    await expect(page.locator('.recent-closed .rc-row').first()).toContainText('维基百科');
  });

  test('点击顶栏新建按钮回到起始页且不弹出地址栏', async ({ page }) => {
    await boot(page);
    await page.locator('.new-tab-btn').click();

    expect(await lastCall(page, 'new_tab')).toEqual({});
    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);
    await expect(page.locator('#omni-panel')).toHaveCount(0);
    await expect(page.locator('#addr')).not.toBeFocused();
  });

  test('收起侧栏与折叠态胶囊接管', async ({ page }) => {
    await boot(page);
    await page.locator('.collapse-btn').click();

    expect(await lastCall(page, 'set_sidebar')).toEqual({ collapsed: true });
    await expect(page.locator('body')).toHaveClass(/collapsed/);
    await expect(page.locator('#sidebar .tab-row')).toHaveCount(0);
    await expect(page.locator('#tab-capsule')).toBeVisible();

    const s = makeSnapshot();
    s.settings.sidebar_collapsed = true;
    await boot(page, s);
    await expect(page.locator('body')).toHaveClass(/collapsed/);
    await expect(page.locator('#sidebar .side-head')).toHaveCount(0);
    await expect(page.locator('#tab-capsule')).toBeVisible();
    await page.locator('#tab-capsule').click();
    await expect(page.locator('#tabs-panel')).toBeVisible();
  });

  test('状态推送更新预算摘要与顶栏而不丢失当前焦点', async ({ page }) => {
    await boot(page);
    await pushSnapshot(page, `
      snap.budget.total_mb = 900;
      snap.budget.loaded = 8;
      snap.budget.live = 5;
    `);
    await expect(page.locator('.budget-chip .chip-mem')).toHaveText('900 MB');
    await expect(page.locator('.budget-chip .chip-load')).toHaveText('8 / 7 已加载');
    await expect(page.locator('.budget-chip .chip-sub')).toHaveText('活跃 5 · 温存 1 · 冷存 1 · 归档 1');
    await expect(page.locator('.budget-chip')).toHaveClass(/over/);
    await expect(page.locator('#mem-pill')).toHaveClass(/warn/);
    await expect(page.locator('#mem-pill .mem-text')).toHaveText('900 MB');
  });
});
