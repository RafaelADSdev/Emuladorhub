export type EmulatorId = 'ruzu' | 'azahar' | 'pcsx2' | 'ppsspp'
export type InstallStatus = 'notInstalled' | 'installed' | 'updateAvailable' | 'needsRepair'
export type InstallPhase = 'resolving' | 'downloading' | 'verifying' | 'extracting' | 'configuring' | 'activating'

export interface InstallProgress {
  phase: InstallPhase
  downloaded: number
  total: number | null
}

export interface UserFile {
  id: string
  label: string
  requirement: 'required' | 'conditional' | 'optional'
  kind: 'file' | 'bios-directory' | 'emulator'
  relativePath: string | null
  guidance: string
  present: boolean | null
}

export interface Emulator {
  id: EmulatorId
  name: string
  console: string
  color: string
  icon: string
  tag: string
  romExtensions: string[]
  installation: {
    status: InstallStatus
    installedTag: string | null
    running: boolean
    missingVisualCpp: boolean
    recoveryPending: boolean
  }
  userFiles: UserFile[]
}

export interface Snapshot {
  root: string
  mode: 'portable' | 'local'
  emulators: Emulator[]
}

export interface LibrarySource {
  id: string
  path: string
  kind: 'file' | 'folder'
  available: boolean
}

export interface Game {
  id: string
  name: string
  path: string
  extension: string
  available: boolean
  installed?: boolean
}

export interface Library {
  sources: LibrarySource[]
  games: Game[]
  fullscreen: boolean
  skipped: number
}

export type LibraryAction =
  | { kind: 'view' | 'rescan' | 'addFile' | 'addFolder' }
  | { kind: 'removeGame'; gameId: string }
  | { kind: 'removeSource'; sourceId: string }
  | { kind: 'setFullscreen'; enabled: boolean }

export type Location =
  | { kind: 'data' | 'visualCpp' }
  | { kind: 'release' | 'emulatorFiles'; id: EmulatorId }
  | { kind: 'userFileFolder'; id: EmulatorId; fileId: string }
