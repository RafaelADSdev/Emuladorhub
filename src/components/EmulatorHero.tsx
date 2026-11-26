import { Download, Play, RefreshCw, Wrench } from 'lucide-react'
import type { CSSProperties } from 'react'
import switchArt from '../assets/switch.webp'
import azaharArt from '../assets/3ds.webp'
// Referência do console fotografada por Evan-Amos. https://commons.wikimedia.org/wiki/File:Sony-PlayStation-2-30001-Console-FL.jpg
import pcsx2Art from '../assets/ps2.webp'
import pspArt from '../assets/psp.webp'
import { useHub } from '../store'
import type { Emulator, EmulatorId, Game, InstallPhase, InstallProgress, InstallStatus } from '../types'

const art: Record<EmulatorId, string> = { ruzu: switchArt, azahar: azaharArt, pcsx2: pcsx2Art, ppsspp: pspArt }

const header: Record<EmulatorId, [string, string]> = {
  ruzu: ['Nintendo', 'Switch'],
  azahar: ['Nintendo', '3DS'],
  pcsx2: ['PlayStation', '2'],
  ppsspp: ['PlayStation', 'Portable'],
}

const actionLabels = {
  notInstalled: { text: 'Instalar', icon: Download },
  updateAvailable: { text: 'Atualizar', icon: RefreshCw },
  needsRepair: { text: 'Reparar', icon: Wrench },
  installed: { text: 'Jogar', icon: Play },
} satisfies Record<InstallStatus, { text: string; icon: typeof Play }>

const phaseLabels: Record<InstallPhase, string> = {
  resolving: 'Localizando pacote',
  downloading: 'Baixando',
  verifying: 'Verificando SHA-256',
  extracting: 'Extraindo arquivos',
  configuring: 'Aplicando configuração portátil',
  activating: 'Finalizando instalação',
}

const mib = new Intl.NumberFormat('pt-BR', { maximumFractionDigits: 1 })

function InstallMeter({ progress }: { progress: InstallProgress }) {
  const determinate = progress.phase === 'downloading' && Boolean(progress.total)
  const percent = determinate ? Math.min(100, Math.floor(progress.downloaded * 100 / (progress.total ?? 1))) : undefined
  return (
    <div className="install-meter">
      <div className="meter-labels">
        <span role="status">{phaseLabels[progress.phase]}</span>
        {progress.phase === 'downloading' && (
          <span>{mib.format(progress.downloaded / 1_048_576)}{progress.total ? ' / ' + mib.format(progress.total / 1_048_576) : ''} MB</span>
        )}
      </div>
      <div
        className={'meter-track' + (determinate ? '' : ' meter-indeterminate')}
        role="progressbar"
        aria-label="Progresso da instalação"
        aria-valuenow={percent}
      >
        <div style={percent === undefined ? undefined : { width: percent + '%' }} />
      </div>
    </div>
  )
}

export function EmulatorHero({ emulator, selectedGame }: { emulator: Emulator; selectedGame?: Game }) {
  const { id, name, tag, color, installation } = emulator
  const { status, installedTag, running, missingVisualCpp } = installation
  const install = useHub((state) => state.install)
  const launch = useHub((state) => state.launch)
  const progress = useHub((state) => state.installs[id])
  const launching = useHub((state) => Boolean(state.launches[id]))
  const { text, icon: Icon } = actionLabels[status]
  const required = emulator.userFiles.find((file) => file.requirement === 'required' && file.present === false)
  const hasGame = Boolean(selectedGame?.available)
  const ready = status === 'installed'
  let detail = 'Pacote Windows x64'
  let caption = 'Disponível para instalação'
  if (status === 'updateAvailable') {
    caption = 'Atualização disponível'
    detail = (installedTag ?? '') + ' → ' + tag
  } else if (status === 'needsRepair') {
    caption = 'Instalação incompleta'
    detail = 'Verifique os arquivos do emulador'
  } else if (ready) {
    caption = hasGame ? selectedGame!.name : 'Instalado'
    detail = hasGame && required ? required.label + ' ausente' : hasGame ? 'Jogo selecionado' : 'Abre o menu do emulador'
  }
  if (running) {
    caption = name + ' em execução'
    detail = 'Feche o emulador para iniciar outro jogo'
  } else if (ready && missingVisualCpp) {
    caption = 'Visual C++ necessário'
    detail = 'Veja a configuração do emulador'
  }

  function primaryAction() {
    if (ready) void launch(id, selectedGame?.id)
    else void install(id)
  }

  return (
    <section className={'hero hero-' + id} aria-labelledby="console-title" style={{ '--console-accent': color } as CSSProperties}>
      <img src={art[id]} className="hero-art" alt="" draggable={false} fetchPriority={id === 'ruzu' ? 'high' : 'auto'} />
      <div className="hero-wash" />
      <div className="hero-content">
        <div className="hero-meta">
          <span className="hero-emulator"><i />{name}</span>
          <span className="hero-version" title={status === 'updateAvailable' ? 'Versão disponível' : 'Versão'}>{status === 'updateAvailable' ? tag : installedTag ?? tag}</span>
        </div>
        <h1 id="console-title">{header[id][0]}<br />{header[id][1]}</h1>
        {progress ? (
          <InstallMeter progress={progress} />
        ) : (
          <div className="hero-actions">
            <button
              type="button"
              className="primary-action"
              disabled={running || launching || (ready && (missingVisualCpp || (hasGame && Boolean(required))))}
              onClick={primaryAction}
            >
              <Icon size={19} strokeWidth={2.2} fill={ready ? 'currentColor' : 'none'} />
              {launching ? 'Abrindo…' : text}
            </button>
            <div className="hero-status">
              <span className={'status-light' + (ready && !missingVisualCpp ? ' status-ready' : '')} />
              <div>
                <strong title={caption}>{caption}</strong>
                <small>{detail}</small>
              </div>
            </div>
          </div>
        )}
      </div>
    </section>
  )
}
