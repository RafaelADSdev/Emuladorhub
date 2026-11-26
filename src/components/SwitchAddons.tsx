import { invoke } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { CheckCircle2, Download, FolderOpen, Layers, PackagePlus, Upload, X } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { Game } from '../types'

const options = {
  update: { label: 'Atualização', group: 'Atualizações', formats: 'NSP ou XCI', icon: Download },
  dlc: { label: 'DLC', group: 'DLCs', formats: 'NSP ou XCI', icon: PackagePlus },
  mod: { label: 'Mod', group: 'Mods', formats: 'ZIP, 7z ou pasta com romfs, exefs ou cheats', icon: Layers },
} as const

type AddonKind = keyof typeof options
const kinds: AddonKind[] = ['update', 'dlc', 'mod']

interface ImportedAddon {
  name: string
  alreadyPresent: boolean
}

interface InstalledAddon {
  id: string
  kind: AddonKind
  name: string
  detail: string | null
}

type InstalledState =
  | { status: 'loading' }
  | { status: 'ready'; entries: InstalledAddon[] }
  | { status: 'error'; message: string }

function errorMessage(reason: unknown) {
  return reason instanceof Error ? reason.message : String(reason)
}

function InstalledAddons({ state, onRetry }: { state: InstalledState; onRetry: () => void }) {
  return (
    <section className="addons-installed" aria-labelledby="addons-installed-title" aria-busy={state.status === 'loading'}>
      <h3 id="addons-installed-title">Instalados</h3>
      {state.status === 'loading' && <p className="addons-list-message" role="status">Lendo complementos…</p>}
      {state.status === 'error' && (
        <div className="addons-list-error">
          <p className="inline-notice" role="alert">{state.message}</p>
          <button type="button" className="quiet-button" onClick={onRetry}>Tentar novamente</button>
        </div>
      )}
      {state.status === 'ready' && (state.entries.length === 0
        ? <p className="addons-list-message" role="status">Nenhum complemento instalado para este jogo.</p>
        : (
          <div className="addons-inventory" role="region" aria-label="Complementos instalados" tabIndex={0}>
            {kinds.map((kind) => {
              const entries = state.entries.filter((entry) => entry.kind === kind)
              if (entries.length === 0) return null
              const { icon: Icon, group } = options[kind]
              return (
                <div key={kind} className="addons-inventory-group">
                  <h4><Icon size={15} aria-hidden="true" /> {group}</h4>
                  <ul>
                    {entries.map((entry) => (
                      <li key={entry.id}>
                        <strong>{entry.name}</strong>
                        {entry.detail && <small>{entry.detail}</small>}
                      </li>
                    ))}
                  </ul>
                </div>
              )
            })}
          </div>
        ))}
    </section>
  )
}

export function SwitchAddons({ game, onClose }: { game: Game; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const working = useRef(false)
  const listRequest = useRef<Promise<InstalledAddon[]> | null>(null)
  const [installed, setInstalled] = useState<InstalledState>({ status: 'loading' })
  const [listRevision, setListRevision] = useState(0)
  const [kind, setKind] = useState<AddonKind>('update')
  const [busy, setBusy] = useState(false)
  const [dragging, setDragging] = useState(false)
  const [error, setError] = useState('')
  const [result, setResult] = useState<ImportedAddon | null>(null)
  const listing = installed.status === 'loading'
  const disabled = busy || listing

  useEffect(() => {
    const element = dialog.current
    element?.showModal()
    return () => element?.close()
  }, [])

  useEffect(() => {
    let active = true
    const request = listRequest.current ??= invoke<InstalledAddon[]>('list_switch_addons', { gameId: game.id })
    void request.then((entries) => {
      if (active) setInstalled({ status: 'ready', entries })
    }, (reason: unknown) => {
      if (active) setInstalled({ status: 'error', message: errorMessage(reason) })
    })
    return () => { active = false }
  }, [game.id, listRevision])

  const refreshInstalled = useCallback(() => {
    listRequest.current = null
    setInstalled({ status: 'loading' })
    setListRevision((revision) => revision + 1)
  }, [])

  const submit = useCallback(async (folder: boolean, droppedPath: string | null = null) => {
    if (working.current || listing) return
    working.current = true
    setBusy(true)
    setError('')
    setResult(null)
    try {
      const imported = await invoke<ImportedAddon | null>('import_switch_addon', {
        gameId: game.id, kind, droppedPath, folder,
      })
      setResult(imported)
      if (imported) refreshInstalled()
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      working.current = false
      setBusy(false)
    }
  }, [game.id, kind, listing, refreshInstalled])

  useEffect(() => {
    let active = true
    const listener = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!active) return
      if (payload.type === 'leave') {
        setDragging(false)
      } else if (payload.type === 'over' || payload.type === 'enter') {
        setDragging(!working.current && !listing)
      } else if (payload.type === 'drop') {
        setDragging(false)
        if (working.current || listing) return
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
  }, [listing, submit])

  return (
    <dialog ref={dialog} className="addons-dialog" aria-labelledby="addons-title" onCancel={(event) => {
      event.preventDefault()
      if (!working.current) onClose()
    }}>
      <header className="addons-header">
        <div>
          <h2 id="addons-title">Complementos</h2>
          <p title={game.name}>{game.name}</p>
        </div>
        <button type="button" className="icon-button" aria-label="Fechar complementos" disabled={busy} onClick={onClose}><X size={17} /></button>
      </header>

      <InstalledAddons state={installed} onRetry={refreshInstalled} />

      <h3 className="addons-add-title">Adicionar complemento</h3>
      <div className="addons-options" role="group" aria-label="Tipo de complemento">
        {kinds.map((option) => {
          const Icon = options[option].icon
          return (
            <button type="button" key={option} className="quiet-button" aria-pressed={kind === option} disabled={disabled} onClick={() => {
              setKind(option)
              setError('')
              setResult(null)
            }}>
              <Icon size={16} /> {options[option].label}
            </button>
          )
        })}
      </div>

      <button type="button" className={'addons-drop' + (dragging ? ' is-dragging' : '')} disabled={disabled} onClick={() => void submit(false)}>
        <Upload size={23} aria-hidden="true" />
        <strong>{busy ? 'Preparando complemento…' : 'Solte o arquivo aqui ou clique para escolher'}</strong>
        <small>{options[kind].formats}</small>
      </button>
      {kind === 'mod' && <button type="button" className="quiet-button addons-folder" disabled={disabled} onClick={() => void submit(true)}>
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
