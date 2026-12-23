const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall } = h;

test.describe('无痕工作区', () => {
  test('工作区菜单有无痕入口，点击进入无痕起始页', async ({ page }) => {
    await boot(page);
    await page.locator('.ws-pill').click();
    const entry = page.locator('[data-action="open-incognito"]');
    await expect(entry).toContainText('打开无痕工作区');
    await entry.click();

    expect(await lastCall(page, 'open_incognito')).toEqual({});
    await expect(page.locator('body')).toHaveClass(/incognito/);
    await expect(page.locator('.ws-pill .ws-name')).toContainText('无痕');
    await expect(page.locator('.incognito-note')).toContainText('不记历史');
    await expect(page.locator('#startpage .sp-greet')).toContainText('无痕工作区');
    await expect(page.locator('#startpage .sp-sub')).toContainText('不隐藏你的 IP');
    // No recently-closed / new-group affordances inside incognito.
    await expect(page.locator('.recent-closed')).toHaveCount(0);
    await expect(page.locator('.new-group-btn')).toHaveCount(0);
  });

  test('无痕标签带标记、地址栏有无痕徽标，关闭不进最近关闭', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await expect(page.locator('body')).toHaveClass(/incognito/);
    const row = page.locator('.tab-row[data-id="p_one"]');
    await expect(row).toHaveCount(1);
    await expect(row.locator('.flag-incognito')).toHaveCount(1);
    await expect(row).toHaveAttribute('draggable', 'false');
    await expect(page.locator('.incognito-badge')).toContainText('无痕');
    await expect(page.locator('#addr')).toHaveValue('https://example.com/private');
    // The shell must not fetch the incognito host's favicon itself.
    await expect(row.locator('.fav-wrap img')).toHaveCount(0);
    await expect(page.locator('#cap-fav img')).toHaveCount(0);

    await row.locator('.tab-close').click();
    expect(await lastCall(page, 'close_tab')).toEqual({ id: 'p_one' });
    await expect(page.locator('.recent-closed')).toHaveCount(0);
  });

  test('关闭无痕工作区先确认销毁，确认后回到普通工作区', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await page.locator('.close-incognito-btn').click();
    await expect(page.locator('.confirm')).toContainText('无法恢复');
    await page.locator('[data-action="confirm-yes"]').click();
    expect(await lastCall(page, 'close_incognito')).toEqual({});
    await expect(page.locator('body')).not.toHaveClass(/incognito/);
    await expect(page.locator('.ws-pill .ws-name')).toHaveText('工作');
  });

  test('无痕内下载面板说明记录只保留在会话内', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await page.locator('[data-action="open-downloads"]').first().click();
    await expect(page.locator('.dl-note')).toContainText('关闭无痕工作区后清除');
    await expect(page.locator('.dl-name')).toHaveText('file.pdf');
  });

  test('无痕标签右键菜单没有固定/移组/归档', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await page.locator('.tab-row[data-id="p_one"]').click({ button: 'right' });
    await expect(page.locator('.ctx-item', { hasText: '在普通工作区打开' })).toHaveCount(1);
    await expect(page.locator('.ctx-item', { hasText: '收藏到普通工作区' })).toHaveCount(1);
    await expect(page.locator('.ctx-item', { hasText: '固定标签' })).toHaveCount(0);
    await expect(page.locator('.ctx-item', { hasText: '移到' })).toHaveCount(0);
    await expect(page.locator('.ctx-item', { hasText: '归档' })).toHaveCount(0);
  });

  test('普通标签右键菜单可「在无痕工作区打开」', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n2"]').click({ button: 'right' });
    const item = page.locator('.ctx-item', { hasText: '在无痕工作区打开' });
    await expect(item).toHaveCount(1);
    await item.click();
    const call = await lastCall(page, 'open_url');
    expect(call.url).toBe('https://developer.mozilla.org/');
    expect(call.opts).toEqual({ forceNew: true, incognito: true });
  });
});
