import { PaperPCCore } from './contract';
import { createDllBackend } from './dllBackend';
import { Logger } from './logger';

// Entry point of the core client: the only module the front-end uses to obtain
// a PaperPCCore. Every command is served by paperpc-core.dll through the napi
// bridge (dllBackend.ts). There is no in-process backend: a missing or
// incompatible DLL is fatal and surfaces to the caller.

export * from './contract';
export { CoreDllError } from './dllBackend';

export type PaperPCCoreOptions = {
	// The PaperPC app root (the directory containing paperpc.ini).
	// DISCOVERY of the root is host policy and stays in the front-end
	// (vscode.env.appRoot derivation); the core validates it and resolves
	// [Storage] at session creation.
	appRoot: string;
	// Raw installed-PaperPC version string (the extension's packageJSON
	// version); null when unknown. The core coerces it internally where
	// comparisons need it, and builds the repository User-Agent from it.
	paperpcVersion: string | null;
	// The SID of the Windows account the session acts for, when it is not the
	// one this process runs as. The core validates it at session creation.
	userSid?: string;
	// Sink for user-facing messages (VSCode notifications / CLI stderr).
	logger: Logger;
};

// Build the DLL-backed core. Throws if the bridge/DLL cannot be loaded or the
// app root does not contain a readable paperpc.ini (the core maps that to
// APP_ROOT_INVALID at session creation).
export function createPaperPCCore(options: PaperPCCoreOptions): PaperPCCore {
	const { appRoot, paperpcVersion, userSid, logger } = options;

	// No userAgent override: the core composes the GUI-style default
	// ("PaperPC/<paperpcVersion>", plus " (portable)" for portable installs)
	// from the session config.
	return createDllBackend({ appRoot, paperpcVersion, userSid, logger }).commands;
}
