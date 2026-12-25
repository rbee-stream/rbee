import 'next/dist/server/node-environment-baseline'
import { unstable_getResponseFromNextConfig } from 'next/experimental/testing/server'
import { expect, it } from 'vitest'
import { INSTALLER_URL } from './lib/constants'
import nextConfig from './next.config'

it.each(['/', '/machines', '/models/huggingface/org--model'])(
  'sends the Content-Security-Policy on %s',
  async (path) => {
    const response = await unstable_getResponseFromNextConfig({ url: `https://rbee.stream${path}`, nextConfig })
    expect(response.headers.get('content-security-policy')).toBe(
      "object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; script-src 'self' 'unsafe-inline'",
    )
  },
)

it.each(['/install', '/install.sh'])('sends %s to the installer', async (path) => {
  const response = await unstable_getResponseFromNextConfig({ url: `https://rbee.stream${path}`, nextConfig })
  expect(response.status).toBe(307)
  expect(response.headers.get('location')).toBe(INSTALLER_URL)
})
