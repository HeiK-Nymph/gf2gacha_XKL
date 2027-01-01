const R2_BASE = 'https://r2.gf2gacha-xkl.uk'

export const REPO_URL = 'https://github.com/HeiK-Nymph/gf2gacha_XKL'
export const RELEASES_URL = `${REPO_URL}/releases`
export const GUIDE_URL = 'https://www.bilibili.com/video/BV1M7AGzuEPk'

/**
 * 各平台的发布信息。
 * version / size / sha256 是 R2 读不到时的兜底值，
 * 页面加载后会尝试用远端 version.json 覆盖。
 * 电脑版使用桶根固定直链 gf2gacha_XKL.zip（始终为最新正式版），
 * 版本/大小/摘要读取 version.json 的 latest 条目（稳定原生版）。
 */
export const platforms = [
  {
    id: 'pc',
    label: '电脑版',
    system: 'Windows 10 / 11',
    icon: 'monitor',
    accent: 'gold',
    fileName: 'gf2gacha_XKL.zip',
    downloadUrl: `${R2_BASE}/gf2gacha_XKL.zip`,
    versionUrl: `${R2_BASE}/version.json`,
    useLatest: true,
    version: '2.0.0',
    size: 3173846,
    sha256: 'ee03eac571f78b65d4e64315690165337087c76e58668575cb8f8333ba1df070',
    summary: '通过本机代理读取游戏请求，单文件原生版。',
    requirements: ['系统：Windows 10 / 11', '首次需装一次 mitmproxy 证书', '进一次「招募 · 访问详情」完成捕获'],
    steps: [
      '解压后运行主程序，点「安装证书」并按指引安装到受信任的根证书颁发机构。',
      '打开游戏，进入「招募 → 访问详情」，等状态栏变成「已捕获」。',
      '回到工具点「更新记录」，五个池子的数据会一起拉取。',
    ],
  },
  {
    id: 'android',
    label: '安卓版',
    system: 'Android',
    icon: 'smartphone',
    accent: 'green',
    fileName: 'gf2gacha_XKL_android.apk',
    downloadUrl: `${R2_BASE}/gf2gacha_XKL_android.apk`,
    versionUrl: `${R2_BASE}/version_android.json`,
    version: '0.1.17',
    size: 9468734,
    sha256: 'd25923957ab04949e816eaa98a1407f5fff7dd661d3d7a8d15c3815ccbeb7789',
    summary: '使用游戏账号登录，直接查询抽卡记录。',
    requirements: ['系统：Android 7.0+，64位ARM设备', '官服 / B服 · 短信或账号密码登录', '无需 root / 证书 / VPN'],
    steps: [
      '安装 APK，首次会提示「未知来源」，允许即可。',
      '打开 App →「添加账号」→ 选择官服或B服 → 短信或账号密码登录。',
      '之后直接进抽卡页，「分享」可导出竖版长图。',
    ],
  },
  {
    id: 'ios',
    label: 'iOS 版',
    system: 'iOS 15+',
    icon: 'smartphone',
    accent: 'blue',
    fileName: 'gf2gacha_XKL_ios_no_sign.ipa',
    downloadUrl: `${R2_BASE}/gf2gacha_XKL_ios_no_sign.ipa`,
    versionUrl: `${R2_BASE}/version_ios.json`,
    version: '0.1.1',
    size: 9412108,
    sha256: '55dbddd25b4a0eb802591b2f1e58510ce47602d87effb1bc9df571fbec7abe22',
    summary: '仅支持官服，需自行签名安装。',
    requirements: ['测试版 · 尚未真机验证', '安装包格式：未签名 IPA', '更新前请先导出记录备份'],
    steps: [
      '下载未签名 IPA，按下方教程选择一种方式安装。',
      '先试用演示模式，再用短信或密码登录官服。新登录可能让游戏掉线。',
      '刷新五池记录，切换卡池查看统计，并导出 JSON 备份。',
    ],
  },
]

export function formatSize(bytes) {
  if (!bytes && bytes !== 0) return '--'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}

export function shortHash(hash) {
  if (!hash) return '--'
  return `${hash.slice(0, 12)}…${hash.slice(-6)}`
}
