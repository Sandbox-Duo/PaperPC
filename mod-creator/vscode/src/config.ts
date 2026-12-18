// https://stackoverflow.com/a/45074641
declare const v8debug: any;
const debug = typeof v8debug === 'object'
            || /--debug|--inspect/.test(process.execArgv.join(' '));

// Repository URLs are not configured here: they are core-internal (resolved
// inside paperpc-core.dll), including the PAPERPC_DEBUG_MODS_URL override.

export default {
	debug: debug ? {
		reactProjectBuildPath: String.raw`C:\PaperPC-dev\paperpc-frontend\dist\apps\paperpc-frontend`,
		appRootPath: String.raw`C:\PaperPC-dev\PaperPC`,
		disableMinimalMode: true,
		disableEnvVarCheck: true,
	} : {
		reactProjectBuildPath: null,
		appRootPath: null,
		disableMinimalMode: false,
		disableEnvVarCheck: false,
	},
};
