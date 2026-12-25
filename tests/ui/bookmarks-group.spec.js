const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall } = h;

function withBookmarks(nodes) {
  const snap = h.makeSnapshot();
  snap.groups = [
    snap.groups[0],
    snap.groups[1],
    { id: 'g-bookmarks', workspace_id: 'ws1', name: '收藏', kind: 'bookmarks', collapsed: false, nodes },
    snap.groups[2],
  ];
  return snap;
}

test.describe('收藏分组', () => {
  test('内置收藏分组展示空态与收藏提示', async ({ page }) => {
    await boot(page, withBookmarks([]));

    const group = page.locator('.group[data-group-id="g-bookmarks"]');
    await expect(group.locator('.group-name')).toHaveText('收藏');
    await expect(group.locator('.group-empty')).toContainText('收藏的标签和导入的 Chrome 书签');
  });

  test('收藏分组不提供整组归档等菜单', async ({ page }) => {
    await boot(page, withBookmarks([]));

    const group = page.locator('.group[data-group-id="g-bookmarks"]');
    await expect(group.locator('[data-action="group-menu"]')).toHaveCount(0);
  });

  test('收藏中的书签点击后走 open_archived', async ({ page }) => {
    const n6 = h.node({
      id: 'n6',
      group_id: 'g-bookmarks',
      title: '收藏文章',
      url: 'https://fav.example.org/',
      state: 'archived',
      retained: true,
      archived_at: h.NOW - 86_400_000,
      path: '工作 / 收藏',
    });
    await boot(page, withBookmarks([n6]));

    const row = page.locator('.tab-row[data-id="n6"]');
    await expect(row).toHaveClass(/state-archived/);
    await row.click();
    expect(await lastCall(page, 'open_archived')).toEqual({ id: 'n6' });
  });
});
