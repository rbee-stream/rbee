import 'next/dist/server/node-environment-baseline'
import { unstable_getResponseFromNextConfig } from 'next/experimental/testing/server'
import { expect, it } from 'vitest'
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
