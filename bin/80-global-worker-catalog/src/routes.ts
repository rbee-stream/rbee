// API Routes for Worker Catalog
// TEAM-453: Added input validation and cache headers

import { Hono } from 'hono'
import { WORKERS } from './data'
import { validateWorkerId } from './middleware/validation'

export const routes = new Hono()

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// WORKER CATALOG ENDPOINTS
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/**
 * GET /workers
 * List all available worker variants
 */
routes.get('/workers', (c) => {
  return c.json({ workers: WORKERS }, 200, {
    'Cache-Control': 'public, max-age=3600, s-maxage=3600', // 1 hour
    'CDN-Cache-Control': 'max-age=3600',
  })
})

/**
 * GET /workers/:id
 * Get a specific worker by ID
 */
routes.get('/workers/:id', validateWorkerId(), (c) => {
  const id = c.req.param('id')
  const worker = WORKERS.find((w) => w.id === id)

  if (!worker) {
    return c.json({ error: 'Worker not found' }, 404)
  }

  return c.json(worker, 200, {
    'Cache-Control': 'public, max-age=3600, s-maxage=3600', // 1 hour
    'CDN-Cache-Control': 'max-age=3600',
  })
})
