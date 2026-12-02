import type { NextConfig } from "next";

const nextConfig: NextConfig = {
	// `curl -fsSL https://rbee.stream/install | sh` runs the installer from the latest release.
	async redirects() {
		const installer = 'https://github.com/rbee-stream/rbee/releases/latest/download/install.sh';
		return [
			{ source: '/install', destination: installer, permanent: false },
			{ source: '/install.sh', destination: installer, permanent: false },
		];
	},
	images: {
		// Resizes CivitAI images through their CDN; see lib/image-loader.ts.
		loader: 'custom',
		loaderFile: './lib/image-loader.ts',
		remotePatterns: [
			{
				protocol: 'https',
				hostname: 'image.civitai.com',
			},
			{
				// Worker cover images, served by the worker catalog
				protocol: 'https',
				hostname: 'gwc.rbee.stream',
			},
		],
	},
};

export default nextConfig;

// Enable calling `getCloudflareContext()` in `next dev`.
// See https://opennext.js.org/cloudflare/bindings#local-access-to-bindings.
import { initOpenNextCloudflareForDev } from "@opennextjs/cloudflare";
if (process.env.NODE_ENV === "development") {
	initOpenNextCloudflareForDev();
}
