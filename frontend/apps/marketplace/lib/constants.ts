// Addresses and the install line. The ports of the queen and the hive are in @rbee/client.
// next.config.ts reads this file too, so it imports nothing.

export const SITE_URL = 'https://rbee.stream'
export const DOCS_URL = 'https://docs.rbee.stream'
export const GITHUB_URL = 'https://github.com/rbee-stream/rbee'
export const INSTALLER_URL = `${GITHUB_URL}/releases/latest/download/install.sh`
export const HUGGINGFACE_URL = 'https://huggingface.co'
export const CIVITAI_URL = 'https://civitai.com'

/** The paths of the installer. They redirect to INSTALLER_URL and are no pages. */
export const INSTALL_PATHS = ['/install', '/install.sh']

/** Installs rbee, queen-rbee and rbee-hive from the latest release. */
export const INSTALL_COMMAND = `curl -fsSL ${SITE_URL}/install | sh`
