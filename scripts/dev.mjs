import net from 'node:net'
import path from 'node:path'
import { spawn } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const __filename = fileURLToPath(import.meta.url)
const __dirname = path.dirname(__filename)
const rootDir = path.resolve(__dirname, '..')

function canBind(port, host) {
  return new Promise((resolve) => {
    const server = net.createServer()

    server.once('error', () => resolve(false))
    server.once('listening', () => {
      server.close(() => resolve(true))
    })
    server.listen(port, host)
  })
}

// Vite binds 127.0.0.1, but macOS allows that even while another dev server
// holds the same port on every interface (Next.js does), and "localhost" would
// then open the other project. A port is only free if both binds succeed.
async function canListen(port) {
  return (await canBind(port, '127.0.0.1')) && (await canBind(port))
}

function getEphemeralPort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer()

    server.once('error', reject)
    server.once('listening', () => {
      const address = server.address()
      server.close(() => {
        if (address && typeof address === 'object') {
          resolve(address.port)
          return
        }

        reject(new Error('Could not determine an available localhost port'))
      })
    })
    server.listen(0, '127.0.0.1')
  })
}

async function findAvailablePort(start) {
  for (let port = start; port < start + 100; port += 1) {
    if (await canListen(port)) return port
  }

  throw new Error(`No available localhost port found from ${start} to ${start + 99}`)
}

// PORT is what preview tools assign, so several branches can run at once and
// each is reachable where the tool expects it. CYCLEMETRY_DEV_PORT overrides it.
// With neither set, any free port will do.
const requestedPort = Number.parseInt(
  process.env.CYCLEMETRY_DEV_PORT || process.env.PORT || '',
  10,
)
const port =
  Number.isFinite(requestedPort) && requestedPort > 0
    ? await findAvailablePort(requestedPort)
    : await getEphemeralPort()
const url = `http://127.0.0.1:${port}`
const extraArgs = process.argv.slice(2)
if (extraArgs[0] === '--') extraArgs.shift()
const tauriBin = path.join(
  rootDir,
  'app',
  'node_modules',
  '.bin',
  process.platform === 'win32' ? 'tauri.cmd' : 'tauri',
)

const config = {
  build: {
    devUrl: url,
    beforeDevCommand: `pnpm -C app vite --host 127.0.0.1 --port ${port} --strictPort`,
  },
}

const child = spawn(tauriBin, ['dev', '--config', JSON.stringify(config), ...extraArgs], {
  cwd: rootDir,
  stdio: 'inherit',
  env: {
    ...process.env,
    CYCLEMETRY_BUILD_STAMP: process.env.CYCLEMETRY_BUILD_STAMP || String(Math.floor(Date.now() / 1000)),
    CYCLEMETRY_DEV_PORT: String(port),
  },
})

child.on('exit', (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal)
    return
  }

  process.exit(code ?? 0)
})
