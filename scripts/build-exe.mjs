import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

if (process.platform !== 'win32' || process.arch !== 'x64') {
  throw new Error('Use Node.js x64 em um Windows x64 para gerar os executáveis do Hub.')
}

const root = fileURLToPath(new URL('../', import.meta.url))
const releaseDir = join(root, 'src-tauri', 'target', 'release')
const outputDir = join(root, 'dist-release')
const config = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'))
const tauriCli = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js')
const build = spawnSync(process.execPath, [tauriCli, 'build', '--bundles', 'nsis', ...process.argv.slice(2)], {
  cwd: root,
  env: { ...process.env, CARGO_TARGET_DIR: join(root, 'src-tauri', 'target') },
  stdio: 'inherit',
})

if (build.error) throw build.error
if (build.status !== 0) process.exit(build.status ?? 1)

mkdirSync(outputDir, { recursive: true })
copyFileSync(join(releaseDir, 'Hub.exe'), join(outputDir, 'Hub.exe'))
copyFileSync(
  join(releaseDir, 'bundle', 'nsis', 'Hub_' + config.version + '_x64-setup.exe'),
  join(outputDir, 'Hub-Setup.exe'),
)
console.log('Executáveis gerados em ' + outputDir)
