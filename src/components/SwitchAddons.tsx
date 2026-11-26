import { invoke } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { CheckCircle2, Download, FolderOpen, Layers, PackagePlus, Upload, X } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { Game } from '../types'

const options = {
  update: { label: 'Atualização', formats: 'NSP ou XCI', icon: Download },
  dlc: { label: 'DLC', formats: 'NSP ou XCI', icon: PackagePlus },
  mod: { label: 'Mod', formats: 'ZIP, 7z ou pasta com romfs, exefs ou cheats', icon: Layers },
} as const

type AddonKind = keyof typeof options
const kinds: AddonKind[] = ['update', 'dlc', 'mod']

interface ImportedAddon {
  name: string
  alreadyPresent: boolean
}

export function SwitchAddons({ game, onClose }: { game: Game; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const working = useRef(false)
  const [kind, setKind] = useState<AddonKind>('update')
  const [busy, setBusy] = useState(false)
  const [dragging, setDragging] = useState(false)
  const [error, setError] = useState('')
  const [result, setResult] = useState<ImportedAddon | null>(null)

  useEffect(() => {
    const element = dialog.current
    element?.showModal()
    return () => element?.close()
  }, [])

  const submit = useCallback(async (folder: boolean, droppedPath: string | null = null) => {
    if (working.current) return
    working.current = true
    setBusy(true)
    setError('')
    setResult(null)
    try {
      const imported = await invoke<ImportedAddon | null>('import_switch_addon', {
        gameId: game.id, kind, droppedPath, folder,
      })
      setResult(imported)
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      working.current = false
      setBusy(false)
    }
  }, [game.id, kind])

  useEffect(() => {
    let active = true
    const listener = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!active) return
      if (payload.type === 'leave') {
        setDragging(false)
      } else if (payload.type === 'over' || payload.type === 'enter') {
        setDragging(!working.current)
      } else if (payload.type === 'drop') {
        setDragging(false)
        if (working.current) return
        const [path] = payload.paths
        if (payload.paths.length !== 1) {
          setError('Solte um complemento por vez.')
          setResult(null)
          return
        }
        void submit(false, path)
      }
    }).catch(() => undefined)
    return () => {
      active = false
      void listener.then((unlisten) => unlisten?.())
    }
  }, [submit])

  return (
    <dialog ref={dialog} className="addons-dialog" aria-labelledby="addons-title" onCancel={(event) => {
      event.preventDefault()
      if (!working.current) onClose()
    }}>
      <header className="addons-header">
        <div>
          <h2 id="addons-title">Adicionar complemento</h2>
          <p title={game.name}>{game.name}</p>
        </div>
        <button type="button" className="icon-button" aria-label="Fechar complementos" disabled={busy} onClick={onClose}><X size={17} /></button>
      </header>

      <div className="addons-options" aria-label="Tipo de complemento">
        {kinds.map((option) => {
          const Icon = options[option].icon
          return (
            <button type="button" key={option} className="quiet-button" aria-pressed={kind === option} disabled={busy} onClick={() => {
              setKind(option)
              setError('')
              setResult(null)
            }}>
              <Icon size={16} /> {options[option].label}
            </button>
          )
        })}
      </div>

      <button type="button" className={'addons-drop' + (dragging ? ' is-dragging' : '')} disabled={busy} onClick={() => void submit(false)}>
        <Upload size={23} aria-hidden="true" />
        <strong>{busy ? 'Preparando complemento…' : 'Solte o arquivo aqui ou clique para escolher'}</strong>
        <small>{options[kind].formats}</small>
      </button>
      {kind === 'mod' && <button type="button" className="quiet-button addons-folder" disabled={busy} onClick={() => void submit(true)}>
        <FolderOpen size={16} /> Selecionar pasta
      </button>}
      {error && <p className="inline-notice addons-message" role="alert">{error}</p>}
      {result && <p className="addons-message addons-result" role="status">
        <CheckCircle2 size={17} />
        <span>{result.alreadyPresent ? 'Já estava adicionado' : 'Adicionado'} · {result.name}</span>
      </p>}
    </dialog>
  )
}
