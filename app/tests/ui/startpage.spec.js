const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, emptySnapshot, lastCall } = h;

function startPageSnapshot() {
  const s = makeSnapshot();
  s.active_tab = null;
  return s;
}

test.describe('起始页', () => {
  test('展示按最近访问排序的标签，点击可激活', async ({ page }) => {
    await boot(page, startPageSnapshot());

    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);
    // Non-archived group tabs sorted by recency; pinned tiles and archived
    // entries live outside the recent list.
    await expect(page.locator('.sp-row')).toHaveCount(4);
    await expect(page.locator('.sp-row .t')).toHaveText([
      'Example Domain',
      'Mozilla 开发者网络',
      'Rust 程序设计语言',
      '维基百科',
    ]);
    await expect(page.locator('.sp-row .badge')).toHaveText(['活跃', '温存', '活跃', '冷存']);

    await page.locator('.sp-row').first().click();
    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n1' });
    await expect(page.locator('#startpage')).toHaveClass(/hidden/);
  });

  test('点击搜索框聚焦地址栏并打开建议面板', async ({ page }) => {
    await boot(page, startPageSnapshot());
    await page.locator('.sp-search').click();
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#omni-panel')).toBeVisible();
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: true });
  });

  test('没有标签时展示空态说明', async ({ page }) => {
    await boot(page, emptySnapshot());
    await expect(page.locator('.sp-empty')).toContainText('还没有标签');
  });

  test('快捷键提示：devtools 显示为 Alt Ctrl I 且预算条目不折行', async ({ page }) => {
    await boot(page, startPageSnapshot());
    const devtools = page.locator('.sp-shortcut', { hasText: '开发者工具' });
    await expect(devtools.locator('kbd')).toHaveText('Alt Ctrl I');
    const budget = page.locator('.sp-shortcut', { hasText: '资源与预算' });
    await expect(budget.locator('kbd')).toHaveText('Ctrl ⇧ M');
    const heights = await page.evaluate(() =>
      [...document.querySelectorAll('.sp-shortcut')].map((el) => Math.round(el.getBoundingClientRect().height))
    );
    expect(new Set(heights).size).toBe(1);
  });

  test('一屏可容纳时不出现滚动条（回归）', async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 1000 });
    await boot(page, startPageSnapshot());
    const m = await page.evaluate(() => {
      const sc = document.querySelector('.sp-scroll');
      return {
        vScroll: sc.scrollHeight > sc.clientHeight + 1,
        hScroll: sc.scrollWidth > sc.clientWidth + 1,
        y: sc.scrollHeight,
        h: sc.scrollHeight,
      };
    });
    expect(m.vScroll).toBe(false);
    expect(m.hScroll).toBe(false);
  });

  test('小窗口允许纵向滚动但不产生横向滚动', async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 560 });
    await boot(page, startPageSnapshot());
    const m = await page.evaluate(() => {
      const sc = document.querySelector('.sp-scroll');
      return {
        vScroll: sc.scrollHeight > sc.clientHeight + 1,
        hScroll: sc.scrollWidth > sc.clientWidth + 1,
      };
    });
    expect(m.vScroll).toBe(true);
    expect(m.hScroll).toBe(false);
  });
});
