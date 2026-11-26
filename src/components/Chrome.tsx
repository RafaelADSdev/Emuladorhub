import { getCurrentWindow } from '@tauri-apps/api/window'
import { AppWindow, ChevronRight, FolderOpen, Gamepad2, Layers2, Minus, RectangleHorizontal, Square, X, type LucideIcon } from 'lucide-react'
import { useEffect, useState, type CSSProperties } from 'react'
import mark from '../assets/hub-mark.png'
import { useHub } from '../store'
import type { Emulator, EmulatorId, Snapshot } from '../types'

const consoleIcons: Record<string, LucideIcon> = {
  switch: RectangleHorizontal,
  'dual-screen': Layers2,
  controller: Gamepad2,
  portable: AppWindow,
}

const compactLabels: Partial<Record<EmulatorId, string>> = { ppsspp: 'PSP' }

export function Titlebar() {
  const [maximized, setMaximized] = useState(false)

  useEffect(() => {
    const window = getCurrentWindow()
    let alive = true
    const update = () => {
      void window.isMaximized().then((value) => { if (alive) setMaximized(value) }).catch(() => {})
    }
    update()
    const subscription = window.onResized(update).catch(() => undefined)
    return () => {
      alive = false
      void subscription.then((unlisten) => unlisten?.())
    }
  }, [])

  async function act(action: 'minimize' | 'toggleMaximize' | 'close') {
    const window = getCurrentWindow()
    await window[action]()
  }

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="wordmark" data-tauri-drag-region>
        <img src={mark} width="28" height="28" alt="" draggable={false} />
        <span>Hub</span>
      </div>
      <div className="titlebar-drag" data-tauri-drag-region />
      <div className="window-controls" aria-label="Controles da janela">
        <button type="button" aria-label="Minimizar" title="Minimizar" onClick={() => void act('minimize')}>
          <Minus size={15} />
        </button>
        <button type="button" aria-label={maximized ? 'Restaurar' : 'Maximizar'} title={maximized ? 'Restaurar' : 'Maximizar'} onClick={() => void act('toggleMaximize')}>
          {maximized ? <Layers2 size={13} strokeWidth={1.8} /> : <Square size={12} strokeWidth={1.8} />}
        </button>
        <button type="button" className="close-window" aria-label="Fechar" title="Fechar" onClick={() => void act('close')}>
          <X size={15} />
        </button>
      </div>
    </header>
  )
}

function ConsoleButton({ emulator, selected }: { emulator: Emulator; selected: boolean }) {
  const select = useHub((state) => state.select)
  const installing = useHub((state) => Boolean(state.installs[emulator.id]))
  const Icon = consoleIcons[emulator.icon] ?? Gamepad2
  const installed = emulator.installation.status === 'installed'
  const running = emulator.installation.running
  const status = running ? 'Em execução' : installing ? 'Instalando' : installed ? 'Instalado' : ''
  const label = compactLabels[emulator.id] ?? emulator.console

  return (
    <button
      className="console-button"
      type="button"
      style={{ '--console-accent': emulator.color } as CSSProperties}
      aria-current={selected ? 'page' : undefined}
      aria-label={status ? label + ', ' + status : label}
      onClick={() => select(emulator.id)}
    >
      <span className="console-icon" aria-hidden="true"><Icon size={18} strokeWidth={1.85} /></span>
      <span className="console-text">
        <strong>{label}</strong>
        <span>{emulator.name}</span>
      </span>
      {status && <span className={'console-dot' + (running || installing ? ' console-dot-live' : '')} title={status} aria-hidden="true" />}
    </button>
  )
}

export function Sidebar({ snapshot, selected }: { snapshot: Snapshot | null; selected: EmulatorId }) {
  const open = useHub((state) => state.open)
  return (
    <aside className="sidebar">
      <nav aria-label="Consoles" className="console-nav">
        <p className="nav-label">Consoles</p>
        {snapshot?.emulators.map((emulator) => (
          <ConsoleButton key={emulator.id} emulator={emulator} selected={selected === emulator.id} />
        ))}
      </nav>
      {snapshot && (
        <button type="button" className="data-link" aria-label="Abrir pasta de dados" onClick={() => void open({ kind: 'data' })} title={snapshot.root}>
          <FolderOpen size={19} strokeWidth={1.65} />
          <span><strong>Pasta de dados</strong><small>{snapshot.mode === 'portable' ? 'Modo portátil' : 'Armazenamento local'}</small></span>
          <ChevronRight size={15} className="data-chevron" />
        </button>
      )}
    </aside>
  )
}
