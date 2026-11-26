import { invoke } from '@tauri-apps/api/core'
import { AlertCircle, ChevronDown, FilePlus2, Folder, FolderPlus, Gamepad2, PackagePlus, RefreshCw, Search, X } from 'lucide-react'
import { useState } from 'react'
import { useHub } from '../store'
import type { Emulator, Game } from '../types'
import { SwitchAddons } from './SwitchAddons'

function GameRow({ game, current, emulator, onAddons }: { game: Game; current: boolean; emulator: Emulator; onAddons: () => void }) {
  const select = useHub((state) => state.selectGame)
  const action = useHub((state) => state.libraryAction)
  const busy = useHub((state) => state.reads[emulator.id])
  return (
    <li className={'game-row' + (current ? ' game-selected' : '')}>
      <button
        type="button"
        className="game-item"
        disabled={!game.available}
        aria-pressed={current}
        onClick={() => select(emulator.id, game.id)}
        title={game.path}
      >
        <span className="game-icon"><Gamepad2 size={17} /></span>
        <span className="game-info">
          <strong>{game.name}</strong>
          <small>{game.installed ? 'Instalado no Azahar' : game.available ? game.path : 'Arquivo indisponível'}</small>
        </span>
        <span className="game-extension">{game.extension}</span>
      </button>
      {emulator.id === 'ruzu' && game.available && ['NSP', 'XCI'].includes(game.extension.toUpperCase()) && (
        <button type="button" className="quiet-button game-addons" title="Ver e adicionar complementos" aria-label={'Complementos de ' + game.name} onClick={onAddons}>
          <PackagePlus size={15} /><span>Complementos</span>
        </button>
      )}
      {!game.installed && (
        <button type="button" className="icon-button remove-game" title="Remover da biblioteca" aria-label={'Remover ' + game.name} disabled={busy}
          onClick={() => void action(emulator.id, { kind: 'removeGame', gameId: game.id })}>
          <X size={16} />
        </button>
      )}
    </li>
  )
}

export function LibraryPanel({ emulator }: { emulator: Emulator }) {
  const [query, setQuery] = useState('')
  const [addonGame, setAddonGame] = useState<Game>()
  const [cia, setCia] = useState<{ status: 'choosing' | 'installed' } | { status: 'error'; message: string }>()
  const { id, romExtensions } = emulator
  const library = useHub((state) => state.libraries[id])
  const reading = useHub((state) => Boolean(state.reads[id]))
  const error = useHub((state) => state.libraryErrors[id])
  const gameId = useHub((state) => state.selection[id])
  const action = useHub((state) => state.libraryAction)
  const emulatorBusy = useHub((state) => Boolean(state.installs[id] || state.launches[id]))
  const games = library?.games ?? []
  const sources = library?.sources ?? []
  const shown = games.filter((game) => game.name.toLocaleLowerCase('pt-BR').includes(query.trim().toLocaleLowerCase('pt-BR')))
  const { status, running, missingVisualCpp } = emulator.installation
  const azaharReady = (status === 'installed' || status === 'updateAvailable') && !missingVisualCpp
  const ciaBusy = cia?.status === 'choosing'
  const canInstallCia = azaharReady && !emulatorBusy && !running && !ciaBusy && !reading

  async function installCia() {
    setCia({ status: 'choosing' })
    try {
      const installed = await invoke<boolean>('install_azahar_cia')
      if (installed) await action(id, { kind: 'view' })
      setCia(installed ? { status: 'installed' } : undefined)
    } catch (reason) {
      setCia({ status: 'error', message: reason instanceof Error ? reason.message : String(reason) })
    }
  }

  return (
    <section className="panel library-panel" aria-labelledby="library-title" aria-busy={reading}>
      <header className="panel-heading library-heading">
        <div className="section-title">
          <h2 id="library-title">Biblioteca</h2>
          {games.length > 0 && <span className="game-count">{games.length} {games.length === 1 ? 'jogo' : 'jogos'}</span>}
        </div>
        <div className="library-actions">
          {id === 'azahar' && (
            <button type="button" className="quiet-button" disabled={!canInstallCia}
              title={running ? 'Feche o Azahar antes de instalar o pacote' : !azaharReady ? 'Instale o Azahar e verifique os requisitos' : 'Selecionar um pacote CIA, BCIA ou ZCIA'}
              onClick={() => void installCia()}>
              <PackagePlus size={16} /><span>Instalar CIA</span>
            </button>
          )}
          <button type="button" className="quiet-button" disabled={reading || ciaBusy} onClick={() => void action(id, { kind: 'addFolder' })} aria-label="Adicionar pasta">
            <FolderPlus size={16} /><span>Pasta</span>
          </button>
          <button type="button" className="quiet-button" disabled={reading || ciaBusy} onClick={() => void action(id, { kind: 'addFile' })} aria-label="Adicionar arquivo">
            <FilePlus2 size={16} /><span>Arquivo</span>
          </button>
        </div>
      </header>

      {ciaBusy && <p className="inline-notice cia-install-status" role="status">Selecione o pacote e aguarde a instalação no Azahar…</p>}
      {cia?.status === 'error' && (
        <p className="inline-notice" role="alert"><AlertCircle size={15} />{cia.message}</p>
      )}
      {cia?.status === 'installed' && <p className="inline-notice cia-install-status" role="status">Pacote CIA instalado.</p>}

      {(error || Boolean(library?.skipped)) && (
        <p className="inline-notice" role="status"><AlertCircle size={15} />{error ?? 'Algumas pastas ou arquivos estavam indisponíveis durante a busca.'}</p>
      )}

      {(games.length > 0 || sources.length > 0 || (id === 'azahar' && azaharReady)) && (
        <div className="library-toolbar">
          <label className="library-search">
            <Search size={16} />
            <input type="search" placeholder="Buscar jogos" aria-label="Buscar jogos" value={query} onChange={(event) => setQuery(event.target.value)} />
          </label>
          {sources.length > 0 && (
            <details className="sources">
              <summary className="quiet-button">Fontes <ChevronDown size={13} /></summary>
              <ul>
                {sources.map((source) => (
                  <li key={source.id}>
                    <span title={source.path}>{source.path}{source.available ? '' : ' · indisponível'}</span>
                    <button type="button" className="icon-button" title="Remover fonte" aria-label={'Remover fonte ' + source.path} disabled={reading}
                      onClick={() => void action(id, { kind: 'removeSource', sourceId: source.id })}>
                      <X size={15} />
                    </button>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {(sources.length > 0 || id === 'azahar') && (
            <button type="button" className="icon-button rescan" title="Atualizar biblioteca" aria-label="Atualizar biblioteca" disabled={reading || ciaBusy}
              onClick={() => void action(id, { kind: 'rescan' })}>
              <RefreshCw size={16} className={reading ? 'spin' : undefined} />
            </button>
          )}
        </div>
      )}

      {shown.length > 0 ? (
        <ul className="game-list">
          {shown.map((game) => <GameRow key={game.id} game={game} current={gameId === game.id} emulator={emulator} onAddons={() => setAddonGame(game)} />)}
        </ul>
      ) : (
        <div className="library-empty" role="status">
          <span className="empty-icon"><Folder size={23} strokeWidth={1.55} /></span>
          <div>
            <strong>{reading ? 'Consultando a biblioteca…' : games.length ? 'Nenhum jogo encontrado' : 'Sua biblioteca está vazia'}</strong>
            <p>{games.length ? 'Tente buscar por outro nome.' : 'Adicione uma pasta ou um arquivo de jogo.'}</p>
          </div>
          {games.length === 0 && (
            <small title={romExtensions.map((extension) => '.' + extension).join(', ')}>
              Formatos como {romExtensions.slice(0, 3).map((extension) => '.' + extension).join(', ')}
            </small>
          )}
        </div>
      )}
      {addonGame && <SwitchAddons key={addonGame.id} game={addonGame} onClose={() => setAddonGame(undefined)} />}
    </section>
  )
}
