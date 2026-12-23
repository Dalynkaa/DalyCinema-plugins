// Собирает catalog.json из файлов plugins/<ключ>/<ключ>-<версия>.wasm.
// Название, описание, значок, адреса и остальное плагин рассказывает о себе сам, поэтому вручную ничего писать не нужно.
//   node build.mjs           переписать каталог
//   node build.mjs --check   только проверить
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = dirname(fileURLToPath(import.meta.url))
const checking = process.argv.includes('--check')
const MAX_WASM = 20 << 20
const MAX_ABI = 2
const TYPES = { 'image/svg+xml': 'svg', 'image/png': 'png', 'image/webp': 'webp', 'image/jpeg': 'jpg' }

/** Описание плагина из его же файла. Ни сети, ни диска у него здесь нет */
function describe(bytes) {
  const { exports: e } = new WebAssembly.Instance(new WebAssembly.Module(bytes), { dalycinema: { host() { throw new Error('описание не должно ничего спрашивать у сервера') } } })
  const abi = e.dc_abi()
  if (abi > MAX_ABI) throw new Error(`договор ${abi} новее, чем знает каталог`)
  const at = BigInt.asUintN(64, e.dc_describe())
  const out = Buffer.from(e.memory.buffer, Number(at >> 32n), Number(at & 0xffffffffn))
  const said = JSON.parse(out.subarray(4, 4 + out.readUInt32LE(0)).toString('utf8'))
  if (!said.ok) throw new Error(said.text ?? 'плагин не рассказал о себе')
  return said.ok
}
/** Картинку из описания кладём рядом с плагином: так каталог остаётся маленьким */
function picture(files, dir, name, data) {
  const [, type, body] = /^data:([\w/+.-]+);base64,(.+)$/s.exec(data ?? '') ?? []
  if (!TYPES[type]) return undefined
  const path = `${dir}/${name}.${TYPES[type]}`
  files.set(path, Buffer.from(body, 'base64'))
  return path
}
function newer(a, b) {
  const [x, y] = [a, b].map(v => v.split(/[.-]/).map(n => (/^\d+$/.test(n) ? Number(n) : -1)))
  for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (y[i] ?? 0) - (x[i] ?? 0)
  return 0
}

const old = existsSync(join(root, 'catalog.json')) ? JSON.parse(readFileSync(join(root, 'catalog.json'), 'utf8')) : { plugins: [] }
const known = new Map(old.plugins.flatMap(p => p.versions.map(v => [v.url, v])))
const files = new Map()
const problems = []
const plugins = []
for (const key of readdirSync(join(root, 'plugins')).sort()) {
  const dir = `plugins/${key}`
  let list
  try { list = readdirSync(join(root, dir)).filter(f => f.endsWith('.wasm')) } catch { continue }
  const versions = []
  for (const file of list) {
    const url = `${dir}/${file}`
    try {
      const bytes = readFileSync(join(root, url))
      if (bytes.length > MAX_WASM) throw new Error('больше 20 МБ')
      const about = describe(bytes)
      if (about.key !== key) throw new Error(`ключ плагина «${about.key}», а папка «${key}»`)
      if (file !== `${key}-${about.version}.wasm`) throw new Error(`файл должен называться ${key}-${about.version}.wasm`)
      const sha256 = createHash('sha256').update(bytes).digest('hex')
      const was = known.get(url)
      // Кто уже поставил версию, сверяет её сумму: подменять вышедший файл нельзя
      if (was && was.sha256 !== sha256) throw new Error('версия уже вышла и изменилась: поднимите номер')
      versions.push({ about, entry: { version: about.version, url, sha256, size: bytes.length, date: was?.date ?? new Date().toISOString().slice(0, 10) } })
    }
    catch (e) { problems.push(`${url}: ${e.message}`) }
  }
  if (!versions.length) { if (!list.length) problems.push(`${dir}: нет файла .wasm`); continue }
  versions.sort((a, b) => newer(a.about.version, b.about.version))
  const a = versions[0].about
  plugins.push({
    key, name: a.name, description: a.description, author: a.author,
    icon: picture(files, dir, 'icon', a.icon),
    screenshots: (a.screenshots ?? []).map((s, i) => picture(files, dir, `shot-${i + 1}`, s)).filter(Boolean),
    links: { ...a.links, site: a.links?.site ?? a.homepage }, readme: a.readme, changelog: a.changelog, license: a.license,
    categories: a.categories, provides: a.provides, hosts: a.hosts, access: a.access,
    versions: versions.map(v => v.entry),
  })
}
for (const url of known.keys()) if (!existsSync(join(root, url))) console.warn(`убран: ${url}`)
if (problems.length) { console.error(problems.join('\n')); process.exit(1) }

files.set('catalog.json', Buffer.from(`${JSON.stringify({ name: 'DalyCinema', plugins }, null, 2)}\n`))
const changed = [...files].filter(([path, body]) => !existsSync(join(root, path)) || !readFileSync(join(root, path)).equals(body))
if (!checking) {
  for (const [path, body] of changed) {
    const to = join(root, path)
    mkdirSync(dirname(to), { recursive: true })
    writeFileSync(`${to}.new`, body)
    renameSync(`${to}.new`, to)
  }
}
console.log(`плагинов: ${plugins.length}, версий: ${plugins.reduce((n, p) => n + p.versions.length, 0)}${changed.length ? `, ${checking ? 'изменятся' : 'обновлены'}: ${changed.map(c => c[0]).join(', ')}` : ''}`)
