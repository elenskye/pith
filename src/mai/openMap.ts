/** Maps/ 下的导图文件夹进导图页，顶层单个文件交给系统打开。 */
export async function openMapTitle(key: string, current: () => boolean, list: () => Promise<readonly { name: string }[]>, openMap: (name: string) => void, openFile: (key: string) => Promise<void>) {
  const name = key.slice(key.indexOf("/") + 1);
  const maps = await list();
  if (!current()) return;
  if (maps.some((map) => map.name === name)) openMap(name);
  else await openFile(key);
}
