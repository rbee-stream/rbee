// Addresses, ports and the install line. The port of a hive is HIVE_PORT of @rbee/client.
// next.config.ts reads this file too, so it imports nothing.

export const QUEEN_PORT = 7833

export const SITE_URL = 'https://rbee.stream'
export const DOCS_URL = 'https://docs.rbee.stream'
export const INSTALL_DOCS_URL = `${DOCS_URL}/getting-started/installation`
export const GITHUB_URL = 'https://github.com/rbee-stream/rbee'
export const INSTALLER_URL = `${GITHUB_URL}/releases/latest/download/install.sh`
export const HUGGINGFACE_URL = 'https://huggingface.co'
export const CIVITAI_URL = 'https://civitai.com'

/** Installs rbee, queen-rbee and rbee-hive from the latest release. `/install` redirects to INSTALLER_URL. */
export const INSTALL_COMMAND = `curl -fsSL ${SITE_URL}/install | sh`
