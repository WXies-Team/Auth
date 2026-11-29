// 给 PWA manifest 的图标补内容哈希（与 vite.config 的 ICON_V 同一算法）。
// Vite 只处理 index.html 与打包产物，public/ 原样拷进 dist，所以 manifest 在这里补。
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const dist = resolve(root, '../internal/ui/dist')
const files = [
  'favicon.ico',
  'apple-touch-icon.png',
  'icons/icon.svg',
  'icons/icon-192.png',
  'icons/icon-512.png',
  'icons/icon-mask.png',
]
const v = createHash('md5').update(files.map((f) => readFileSync(resolve(dist, f))).join('')).digest('hex').slice(0, 8)
const file = resolve(dist, 'manifest.webmanifest')
writeFileSync(file, readFileSync(file, 'utf8').replace(/("src":\s*")(\/icons\/[^"?]+)(")/g, `$1$2?v=${v}$3`))
