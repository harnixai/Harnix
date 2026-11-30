/**
 * @harnix/testkit —— LIVE 测试（testing.md）：起真的 harnix，经 @harnix/core 说协议，从 Playwright 驱动。
 */

export { ROOT, RECORDINGS, SCRATCH_ROOT, STRICT_ROOT, type ModelMode, carrier, envFile, hasModel, livePrimary, loadEnv, modelMode, sleep } from "./env.ts";
export { type Backend, type LaunchOptions, alive, binary, freePort, gone, makeProject, scratchDir, startHarnix } from "./launcher.ts";
export { type Answerer, type Frame, type TestClient, Inconclusive, assert, connect, coverage, dropSessions, finish, inconclusive, runTurn } from "./api.ts";
export { type TestFixtures, type WorkerFixtures, expect, launchFor, test, topology } from "./fixtures.ts";
export { type RecordOptions, type Recorded, mergeRecordings, record, recordingsCheck } from "./record.ts";
export { type Suite, type SuiteContext, type SuiteMeta, defineSuite } from "./suite.ts";

/** The old harness's name for `startHarnix`, so migrated suites read as they did. */
export { startHarnix as startBackend } from "./launcher.ts";
