export function upgradeText(version: string, minimum: string, required: boolean): string {
  const impact = required ? "当前工厂已暂停向这台电脑派活" : "工厂正在等这台电脑升级，手上的任务可以继续";
  return `${impact}。插件当前为 ${version}，至少需要 ${minimum}。请在插件详情点「检查更新」，再点「下载并安装」。`;
}
