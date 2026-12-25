# @rbee/ui

The controls and the theme that the rbee apps share: the desktop app (`bin/00_rbee_keeper/ui`), the queen and hive pages
(`bin/10_queen_rbee/ui/app`, `bin/20_rbee_hive/ui/app`), the site (`frontend/apps/marketplace`) and the docs
(`frontend/apps/user-docs`).

```tsx
import './globals.css'
import { Button } from '@rbee/ui/atoms/Button'
import { ThemeToggle } from '@rbee/ui/molecules'
import { cn } from '@rbee/ui/utils'
```

The package has no build. Each app has one style sheet, which compiles that of this package together with its own classes:

```css
@import "@rbee/ui/globals";
@source "./**/*.{ts,tsx}";
```

The export `styles.css` is the same sheet, for the private apps.

What only one app uses belongs in that app. `pnpm check:web` (in CI too) fails for a unit that no app imports, and for one
that needs Next. The units in `only-for-submodule-apps.json` are here for the private apps `commercial` and `admin`, which
are submodules, and go with them.

`pnpm dev` shows the components on http://localhost:6006.
