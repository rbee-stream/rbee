import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'
import { TauriProvider } from './contexts/TauriContext'
import { commands, type LogLine, type ServiceState } from './generated/bindings'

let log: (line: LogLine) => void

vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '1.2.3' }))
vi.mock('./generated/bindings', () => {
  const names = [
    ...['queenStatus', 'queenStart', 'queenStop', 'queenPage', 'machineList', 'sshHosts', 'hiveStatus', 'hiveStart'],
    ...['hiveStop', 'hiveRestart', 'hiveInstall', 'hiveUninstall', 'hivePage', 'hivePairingCode', 'openUrl'],
  ]
  return {
    commands: Object.fromEntries(names.map((name) => [name, vi.fn()])),
    events: {
      logLine: {
        listen: async (callback: (event: { payload: LogLine }) => void) => {
          log = (payload) => callback({ payload })
          return () => {}
        },
      },
    },
  }
})

const ok = <T,>(data: T) => ({ status: 'ok' as const, data })
const failed = (error: string) => ({ status: 'error' as const, error })
const fake = vi.mocked(commands)

/** The states of the services, which their commands change */
let states: Record<'queen' | 'localhost' | 'gpu', ServiceState>

beforeEach(() => {
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {} })
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  vi.stubGlobal('matchMedia', () => ({ addEventListener() {}, removeEventListener() {} }))
  Element.prototype.scrollIntoView = () => {}
  states = { queen: 'stopped', localhost: 'stopped', gpu: 'running' }
  const machine = { ssh: null, has_token: false }
  fake.machineList.mockResolvedValue(
    ok([
      { ...machine, name: 'gpu', url: 'http://gpu:7835', source: 'file' },
      { ...machine, name: 'localhost', url: null, source: 'local' },
    ]),
  )
  fake.sshHosts.mockResolvedValue(ok(['new-pc']))
  fake.queenStatus.mockImplementation(async () => ok(states.queen))
  fake.queenPage.mockResolvedValue(failed('The queen does not run'))
  fake.hiveStatus.mockImplementation(async (name) => ok(states[name as 'gpu' | 'localhost']))
  fake.hivePage.mockImplementation(async (name) => ok({ url: `http://${name}:7835`, token: 'a+b' }))
})
afterEach(() => {
  cleanup()
  vi.resetAllMocks()
  vi.unstubAllGlobals()
  window.history.replaceState(null, '', '/')
})

function open(path = '/') {
  window.history.replaceState(null, '', path)
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <TauriProvider>
        <App />
      </TauriProvider>
    </QueryClientProvider>,
  )
}

const card = async (name: string) => within(await screen.findByRole('region', { name }))
type Card = Awaited<ReturnType<typeof card>>
const button = (scope: Card | typeof screen, name: string) => scope.getByRole<HTMLButtonElement>('button', { name })

it('shows why a command failed, and no success', async () => {
  fake.queenStart.mockResolvedValue(failed('the port is taken'))
  open()
  const queen = await card('Queen')
  await queen.findByText('Stopped')
  fireEvent.click(button(queen, 'Start'))
  expect((await queen.findByRole('alert')).textContent).toBe('the port is taken')
  expect(queen.getByText('Stopped')).toBeTruthy()

  fake.queenStart.mockImplementation(async () => {
    states.queen = 'running'
    return ok(null)
  })
  await vi.waitFor(() => expect(button(queen, 'Start').disabled).toBe(false))
  fireEvent.click(button(queen, 'Start'))
  expect(await queen.findByText('Running')).toBeTruthy()
  expect(queen.queryByRole('alert')).toBeNull()
})

it('holds up only the buttons of the service that is busy', async () => {
  let finish = (_: ReturnType<typeof ok<null>>) => {}
  fake.queenStart.mockReturnValue(
    new Promise((resolve) => {
      finish = resolve
    }),
  )
  open()
  const [queen, gpu] = [await card('Queen'), await card('gpu Hive')]
  await gpu.findByText('Running')
  fireEvent.click(button(queen, 'Start'))
  await vi.waitFor(() => expect(button(queen, 'Start').disabled).toBe(true))
  expect(button(gpu, 'Stop').disabled).toBe(false)
  finish(ok(null))
  await vi.waitFor(() => expect(button(queen, 'Start').disabled).toBe(false))
})

it('says why the state of a machine is not known', async () => {
  fake.hiveStatus.mockResolvedValue(failed('Install it with: rbee hive install gpu'))
  open()
  const gpu = await card('gpu Hive')
  expect((await gpu.findByRole('alert')).textContent).toContain('rbee hive install gpu')
  expect(gpu.getByText('Unknown')).toBeTruthy()
})

it('installs only on a chosen machine, keeps the choice when that fails, and forgets it when it worked', async () => {
  fake.hiveInstall.mockResolvedValue(failed('no connection'))
  open()
  const install = await card('Install Hive')
  await install.findByText('Choose a machine')
  expect(button(install, 'Install and start').disabled).toBe(true)

  fireEvent.keyDown(install.getByRole('combobox'), { key: 'ArrowDown' })
  expect(screen.getAllByRole('option').map((option) => option.textContent)).toEqual(['new-pc', 'gpu'])
  fireEvent.keyDown(screen.getByRole('option', { name: 'new-pc' }), { key: 'Enter' })
  fireEvent.click(button(install, 'Install and start'))
  expect((await install.findByRole('alert')).textContent).toBe('no connection')
  await vi.waitFor(() => expect(button(install, 'Install and start').disabled).toBe(false))

  fake.hiveInstall.mockResolvedValue(ok(null))
  fireEvent.click(button(install, 'Install and start'))
  await install.findByText('Choose a machine')
  expect(fake.hiveInstall).toHaveBeenLastCalledWith('new-pc')
  expect(button(install, 'Install and start').disabled).toBe(true)
})

it('keeps a machine busy while its hive is installed, also after the page was left', async () => {
  let finish = (_: ReturnType<typeof failed>) => {}
  fake.hiveInstall.mockReturnValue(
    new Promise((resolve) => {
      finish = resolve
    }),
  )
  open()
  let install = await card('Install Hive')
  await install.findByText('Choose a machine')
  await (await card('gpu Hive')).findByText('Running')
  fireEvent.keyDown(install.getByRole('combobox'), { key: 'ArrowDown' })
  fireEvent.keyDown(screen.getByRole('option', { name: 'gpu' }), { key: 'Enter' })
  fireEvent.click(button(install, 'Install and start'))
  await install.findByText('Installing')
  expect(button(await card('gpu Hive'), 'Stop').disabled).toBe(true)

  fireEvent.click(screen.getByRole('link', { name: 'Help' }))
  await vi.waitFor(() => expect(screen.queryByRole('region', { name: 'Install Hive' })).toBeNull())
  fireEvent.click(screen.getByRole('link', { name: 'Services' }))
  install = await card('Install Hive')
  expect(button(install, 'Installing').disabled).toBe(true)
  expect(button(await card('gpu Hive'), 'Stop').disabled).toBe(true)

  finish(failed('no connection'))
  expect((await install.findByRole('alert')).textContent).toBe('no connection')
  expect(install.getByRole('combobox').textContent).toBe('gpu')
  expect(fake.hiveInstall).toHaveBeenCalledTimes(1)
})

it('does not install on a machine whose hive has another command', async () => {
  fake.hiveStop.mockReturnValue(new Promise(() => {}))
  open()
  const [install, gpu] = [await card('Install Hive'), await card('gpu Hive')]
  await install.findByText('Choose a machine')
  await gpu.findByText('Running')
  fireEvent.keyDown(install.getByRole('combobox'), { key: 'ArrowDown' })
  fireEvent.keyDown(screen.getByRole('option', { name: 'gpu' }), { key: 'Enter' })
  expect(button(install, 'Install and start').disabled).toBe(false)
  fireEvent.click(button(gpu, 'Stop'))
  await vi.waitFor(() => expect(button(install, 'Install and start').disabled).toBe(true))
})

it('shows the page of a machine with its token, and its pairing code when asked', async () => {
  fake.hivePairingCode.mockResolvedValueOnce(failed('no such command')).mockResolvedValue(ok('ABCD-EFGH'))
  open('/hive/gpu')
  const frame = await screen.findByTitle<HTMLIFrameElement>('gpu Hive web interface')
  expect(frame.src).toBe('http://gpu:7835/#token=a%2Bb')

  fireEvent.click(button(screen, 'Show pairing code'))
  expect((await screen.findByRole('alert')).textContent).toBe('no such command')
  fireEvent.click(button(screen, 'Show pairing code'))
  expect(await screen.findByText('ABCD-EFGH')).toBeTruthy()
})

it('offers to start a service that does not run, in place of its page', async () => {
  fake.queenStart.mockResolvedValue(failed('the port is taken'))
  open('/queen')
  fireEvent.click(await screen.findByRole('button', { name: 'Start' }))
  expect((await screen.findByRole('alert')).textContent).toBe('the port is taken')
  expect(document.querySelector('iframe')).toBeNull()
})

it('shows the page of a service that is started from a terminal', async () => {
  open('/queen')
  expect(await screen.findByText('Queen does not run.')).toBeTruthy()
  states.queen = 'running'
  fake.queenPage.mockResolvedValue(ok({ url: 'http://127.0.0.1:7833', token: null }))
  expect(await screen.findByTitle('Queen web interface', {}, { timeout: 3000 })).toBeTruthy()
})

it('shows the version of the app and why a website did not open', async () => {
  fake.openUrl.mockResolvedValue(failed('no browser'))
  open()
  expect(await screen.findByText('v1.2.3')).toBeTruthy()
  fireEvent.click(button(screen, 'rbee.stream'))
  expect((await screen.findByRole('alert')).textContent).toBe('no browser')
})

it('keeps the last 500 lines of the log, newest first', async () => {
  open()
  const panel = screen.getByRole('log')
  act(() => {
    for (let time = 0; time <= 500; time++) log({ time, level: 'WARN', target: 'rbee::hives', text: `line ${time}.` })
  })
  const text = panel.textContent ?? ''
  expect(text.indexOf('line 500.')).toBeLessThan(text.indexOf('line 499.'))
  expect(text).toContain('line 1.')
  expect(text).not.toContain('line 0.')
  expect(text).toMatch(/rbee::hives.*WARN/)
  expect(screen.getByText('500 lines')).toBeTruthy()
})
