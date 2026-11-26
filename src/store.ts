import { Channel, invoke } from '@tauri-apps/api/core'
import { create } from 'zustand'
import type { EmulatorId, InstallProgress, Library, LibraryAction, Location, Snapshot } from './types'

type ByEmulator<T> = Partial<Record<EmulatorId, T>>

interface HubStore {
  snapshot: Snapshot | null
  startupError: string | null
  selected: EmulatorId
  selection: ByEmulator<string>
  libraries: ByEmulator<Library>
  reads: ByEmulator<boolean>
  installs: ByEmulator<InstallProgress>
  launches: ByEmulator<boolean>
  libraryErrors: ByEmulator<string>
  actionErrors: ByEmulator<string>
  refresh: () => Promise<void>
  select: (id: EmulatorId) => void
  selectGame: (id: EmulatorId, gameId: string) => void
  libraryAction: (id: EmulatorId, action: LibraryAction) => Promise<void>
  install: (id: EmulatorId) => Promise<void>
  launch: (id: EmulatorId, gameId?: string) => Promise<void>
  open: (target: Location) => Promise<void>
}

let refreshSequence = 0

function message(error: unknown): string {
  return typeof error === 'string'
    ? error
    : error instanceof Error
      ? error.message
      : 'O Hub não conseguiu concluir a operação.'
}

export const useHub = create<HubStore>((set, get) => ({
  snapshot: null,
  startupError: null,
  selected: 'ruzu',
  selection: {},
  libraries: {},
  reads: {},
  installs: {},
  launches: {},
  libraryErrors: {},
  actionErrors: {},

  refresh: async () => {
    const sequence = ++refreshSequence
    try {
      const snapshot = await invoke<Snapshot>('get_hub_state')
      if (sequence === refreshSequence) set({ snapshot, startupError: null })
    } catch (error) {
      if (sequence === refreshSequence && !get().snapshot) set({ startupError: message(error) })
    }
  },

  select: (id) => set({ selected: id }),

  selectGame: (id, gameId) => set((state) => ({
    selection: { ...state.selection, [id]: gameId },
    actionErrors: { ...state.actionErrors, [id]: undefined },
  })),

  libraryAction: async (id, action) => {
    if (get().reads[id]) return
    set((state) => ({
      reads: { ...state.reads, [id]: true },
      libraryErrors: { ...state.libraryErrors, [id]: undefined },
    }))
    try {
      const library = await invoke<Library>('manage_library', { id, action })
      set((state) => ({
        libraries: { ...state.libraries, [id]: library },
        selection: {
          ...state.selection,
          [id]: library.games.some((game) => game.id === state.selection[id] && game.available)
            ? state.selection[id]
            : undefined,
        },
      }))
    } catch (error) {
      set((state) => ({ libraryErrors: { ...state.libraryErrors, [id]: message(error) } }))
    } finally {
      set((state) => ({ reads: { ...state.reads, [id]: false } }))
    }
  },

  install: async (id) => {
    if (get().installs[id] || get().launches[id]) return
    set((state) => ({
      installs: { ...state.installs, [id]: { phase: 'resolving', downloaded: 0, total: null } },
      actionErrors: { ...state.actionErrors, [id]: undefined },
    }))
    const progress = new Channel<InstallProgress>()
    progress.onmessage = (event) => set((state) => (
      state.installs[id] ? { installs: { ...state.installs, [id]: event } } : state
    ))
    try {
      await invoke('install_emulator', { id, progress })
    } catch (error) {
      set((state) => ({ actionErrors: { ...state.actionErrors, [id]: message(error) } }))
    } finally {
      await get().refresh()
      set((state) => ({ installs: { ...state.installs, [id]: undefined } }))
    }
  },

  launch: async (id, gameId) => {
    if (get().launches[id] || get().installs[id]) return
    set((state) => ({
      launches: { ...state.launches, [id]: true },
      actionErrors: { ...state.actionErrors, [id]: undefined },
    }))
    try {
      await invoke('launch_emulator', { id, gameId: gameId ?? null })
    } catch (error) {
      set((state) => ({ actionErrors: { ...state.actionErrors, [id]: message(error) } }))
    } finally {
      await get().refresh()
      set((state) => ({ launches: { ...state.launches, [id]: false } }))
    }
  },

  open: async (target) => {
    const id = 'id' in target ? target.id : get().selected
    set((state) => ({ actionErrors: { ...state.actionErrors, [id]: undefined } }))
    try {
      await invoke('open_location', { target })
    } catch (error) {
      set((state) => ({ actionErrors: { ...state.actionErrors, [id]: message(error) } }))
    }
  },
}))
