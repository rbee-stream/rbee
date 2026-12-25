import { withThemeByClassName } from '@storybook/addon-themes'
import type { Preview } from '@storybook/nextjs'
import './styles.css'

const preview: Preview = {
  parameters: {
    controls: {
      matchers: {
        color: /(background|color)$/i,
        date: /Date$/i,
      },
    },
    backgrounds: {
      disabled: true,
    },
  },
  decorators: [
    withThemeByClassName({
      themes: {
        light: '',
        dark: 'dark',
      },
      defaultTheme: 'light',
      // Apply the class to the html element (same as next-themes)
      parentSelector: 'html',
    }),
  ],
}

export default preview
