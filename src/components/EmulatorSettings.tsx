import { AlertCircle, ArrowUpRight, ChevronDown, FolderOpen, Monitor, Play, Settings2 } from 'lucide-react'
import { useHub } from '../store'
import type { Emulator } from '../types'

export function EmulatorSettings({ emulator }: { emulator: Emulator }) {
  const { id, installation, userFiles } = emulator
  const library = useHub((state) => state.libraries[id])
  const libraryBusy = useHub((state) => state.reads[id])
  const launchBusy = useHub((state) => state.launches[id])
  const installing = useHub((state) => Boolean(state.installs[id]))
  const action = useHub((state) => state.libraryAction)
  const open = useHub((state) => state.open)
  const launch = useHub((state) => state.launch)
  const installed = installation.status === 'installed' || installation.status === 'updateAvailable'
  const mayOpen = installed && !installation.running && !installation.missingVisualCpp && !installing && !launchBusy

  return (
    <section className="panel settings-panel" aria-labelledby="settings-title">
      <header className="panel-heading">
        <div className="section-title"><Settings2 size={18} /><h2 id="settings-title">Configuração</h2></div>
      </header>
      <div className="settings-list">
        <label className="setting-row">
          <span><Monitor size={17} />Tela cheia</span>
          <input
            type="checkbox"
            role="switch"
            className="setting-switch"
            checked={library?.fullscreen ?? false}
            disabled={libraryBusy}
            onChange={(event) => void action(id, { kind: 'setFullscreen', enabled: event.target.checked })}
          />
        </label>
        <button type="button" className="setting-row settings-button" onClick={() => void open({ kind: 'release', id })}>
          <span>Release oficial</span><ArrowUpRight size={16} />
        </button>
        {installed && (
          <button type="button" className="setting-row settings-button" disabled={!mayOpen} onClick={() => void launch(id)}>
            <span><Play size={16} />Abrir emulador</span><ArrowUpRight size={16} />
          </button>
        )}
        {(installed || installation.status === 'needsRepair' || installation.recoveryPending) && (
          <button type="button" className="setting-row settings-button" onClick={() => void open({ kind: 'emulatorFiles', id })}>
            <span><FolderOpen size={16} />Arquivos do emulador</span><ArrowUpRight size={16} />
          </button>
        )}
        {installation.missingVisualCpp && (
          <button type="button" className="setting-row settings-button requirement-link" onClick={() => void open({ kind: 'visualCpp' })}>
            <span><AlertCircle size={16} />Instalar Visual C++ x64</span><ArrowUpRight size={16} />
          </button>
        )}
        {userFiles.length > 0 && (
          <details className="console-files">
            <summary className="setting-row">
              <span>Arquivos do console</span><ChevronDown size={16} />
            </summary>
            <ul>
              {userFiles.map((file) => (
                <li key={file.id}>
                  <div className="requirement-title">
                    <strong>{file.label}</strong>
                    {file.present === true && <small>Encontrado</small>}
                    {file.present === false && file.requirement === 'required' && <small className="requirement-missing">Obrigatório</small>}
                  </div>
                  <p>{file.guidance}</p>
                  {file.relativePath && installed && (
                    <button type="button" className="small-link" onClick={() => void open({ kind: 'userFileFolder', id, fileId: file.id })}>
                      <FolderOpen size={14} />Abrir pasta
                    </button>
                  )}
                </li>
              ))}
            </ul>
          </details>
        )}
      </div>
    </section>
  )
}
