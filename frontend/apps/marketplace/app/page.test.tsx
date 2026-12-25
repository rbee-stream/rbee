import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'
import Home from './page'

it('gives the queen its own key in the example, not the token of a hive', () => {
  const text = renderToStaticMarkup(<Home />).replace(/<[^>]*>/g, '')
  expect(text).toContain('api_key=&quot;your-queen-key&quot;')
})
