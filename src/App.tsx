import { AlertCircle, RefreshCw } from 'lucide-react'
import { useEffect, type CSSProperties } from 'react'
import { Sidebar, Titlebar } from './components/Chrome'
import { EmulatorHero } from './components/EmulatorHero'
import { EmulatorSettings } from './components/EmulatorSettings'
import { LibraryPanel } from './components/LibraryPanel'
import { useHub } from './store'

export function App() {
  const snapshot = useHub((state) => state.snapshot)
  const startupError = useHub((state) => state.startupError)
  const selected = useHub((state) => state.selected)
  const error = useHub((state) => state.actionErrors[selected])
  const library = useHub((state) => state.libraries[selected])
  const gameId = useHub((state) => state.selection[selected])
  const refresh = useHub((state) => state.refresh)
  const libraryAction = useHub((state) => state.libraryAction)
  const emulator = snapshot?.emulators.find((emulator) => emulator.id === selected)
  const game = library?.games.find((game) => game.id === gameId && game.available)

  useEffect(() => {
    void refresh()
    const timer = window.setInterval(() => {
      if (!document.hidden) void refresh()
    }, 3000)
    const resume = () => { if (!document.hidden) void refresh() }
    document.addEventListener('visibilitychange', resume)
    window.addEventListener('focus', resume)
    return () => {
      window.clearInterval(timer)
      document.removeEventListener('visibilitychange', resume)
      window.removeEventListener('focus', resume)
    }
  }, [refresh])

  useEffect(() => {
    if (emulator?.id) void libraryAction(emulator.id, { kind: 'view' })
  }, [emulator?.id, libraryAction])

  return (
    <div className="app-shell">
      <Titlebar />
      <Sidebar snapshot={snapshot} selected={selected} />
      <main className="main-area" aria-label="Detalhes do console" style={{ '--console-accent': emulator?.color } as CSSProperties}>
        {emulator ? (
          <div className="console-page" key={emulator.id}>
            <EmulatorHero emulator={emulator} selectedGame={game} />
            {error && <div className="action-error" role="alert"><AlertCircle size={18} /><p>{error}</p></div>}
            <div className="console-details">
              <LibraryPanel key={emulator.id} emulator={emulator} />
              <EmulatorSettings emulator={emulator} />
            </div>
          </div>
        ) : (
          <div className="startup" role="status">
            {startupError ? (
              <>
                <AlertCircle size={26} />
                <h1>Não foi possível carregar o Hub</h1>
                <p>{startupError}</p>
                <button type="button" className="quiet-button" onClick={() => void refresh()}><RefreshCw size={16} />Tentar novamente</button>
              </>
            ) : (
              <><RefreshCw size={23} className="spin" /><h1>Carregando consoles…</h1></>
            )}
          </div>
        )}
      </main>
    </div>
  )
}
