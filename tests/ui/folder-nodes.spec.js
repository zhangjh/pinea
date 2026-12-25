const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, callsOf } = h;

function snapshotWithFolders() {
  const snap = h.makeSnapshot();
  const archive = snap.groups.find((g) => g.id === 'g-archive');
  archive.nodes.push(
    h.node({
      id: 'f1',
      group_id: 'g-archive',
      kind: 'folder',
      collapsed: false,
      title: '技术',
      url: '',
      domain: '',
      state: 'archived',
      path: '工作 / 已归档',
    }),
    h.node({
      id: 'f2',
      group_id: 'g-archive',
      parent_id: 'f1',
      kind: 'folder',
      collapsed: false,
      title: '前端',
      url: '',
      domain: '',
      state: 'archived',
      path: '工作 / 已归档',
    }),
    h.node({
      id: 'b1',
      group_id: 'g-archive',
      parent_id: 'f2',
      title: 'React',
      url: 'https://react.dev/',
      state: 'archived',
      retained: true,
      path: '工作 / 已归档',
    })
  );
  return snap;
}

async function openArchive(page) {
  await page.locator('[data-action="toggle-group"][data-id="g-archive"]').click();
}

test.describe('归档组书签目录节点', () => {
  test('按层级缩进渲染，点击目录折叠/展开且不激活标签', async ({ page }) => {
    await boot(page, snapshotWithFolders());
    await openArchive(page);

    const foldTech = page.locator('.tab-row.folder[data-id="f1"]');
    const foldFront = page.locator('.tab-row.folder[data-id="f2"]');
    const leaf = page.locator('.tab-row[data-id="b1"]');
    await expect(foldTech).toContainText('技术');
    await expect(foldFront).toContainText('前端');
    await expect(leaf).toContainText('React');
    // 目录与书签按深度缩进：一级目录 0，二级目录 1，书签 2。
    await expect(foldFront).toHaveClass(/child/);
    await expect(foldFront).toHaveAttribute('style', /--depth:1/);
    await expect(leaf).toHaveClass(/child/);
    await expect(leaf).toHaveAttribute('style', /--depth:2/);

    await foldTech.click();
    await expect.poll(async () => (await callsOf(page, 'toggle_folder')).length).toBe(1);
    await expect(foldFront).toHaveCount(0);
    await expect(leaf).toHaveCount(0);
    await expect(foldTech).toBeVisible();
    expect(await callsOf(page, 'activate_tab')).toEqual([]);

    await foldTech.click();
    await expect(foldFront).toBeVisible();
    await expect(leaf).toBeVisible();
  });

  test('删除目录会连带删除其中的书签', async ({ page }) => {
    await boot(page, snapshotWithFolders());
    await openArchive(page);

    await page.locator('[data-action="delete-folder"][data-id="f1"]').click();
    await expect(page.locator('.confirm h3')).toContainText('删除书签目录');
    await page.locator('[data-action="confirm-yes"]').click();

    await expect.poll(async () => (await callsOf(page, 'delete_node')).length).toBe(1);
    await expect(page.locator('.tab-row.folder')).toHaveCount(0);
    await expect(page.locator('.tab-row[data-id="b1"]')).toHaveCount(0);
  });
});
