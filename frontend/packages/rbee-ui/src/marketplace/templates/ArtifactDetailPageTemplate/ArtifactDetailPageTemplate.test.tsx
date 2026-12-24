import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import { ArtifactDetailPageTemplate } from './ArtifactDetailPageTemplate'

it('sanitizes the description', () => {
  const { container } = render(
    <ArtifactDetailPageTemplate
      name="worker"
      description={'<b>Runs</b> models<script>alert(1)</script><img src="x" onerror="alert(1)">'}
      mainContent={null}
    />,
  )
  expect(container.querySelector('b')?.textContent).toBe('Runs')
  expect(container.querySelector('script, [onerror]')).toBeNull()
  expect(container.textContent).not.toContain('alert')
})
