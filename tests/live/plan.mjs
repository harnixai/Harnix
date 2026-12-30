// A single invocation preserves Playwright's own filters. The check layers always run complete
// suites, with an explicit environment so a developer's shell cannot narrow CI coverage.
const topologies = ["single_duplex", "split_streams"];
const carriers = ["wasm", "process"];

function choice(flag, value, choices) {
  if (!choices.includes(value)) throw new Error(`${flag} expects ${choices.join(" or ")}, got ${value ?? "no value"}`);
  return value;
}

function matrix(layer, inherited) {
  choice("--matrix", layer, ["api", "live", "browser", "flash", "sidecar", "inbox"]);
  if (layer === "inbox") {
    return ["api", "ui"].flatMap((project) => carriers.flatMap((carrier) => topologies.map((topology) => ({
      label: [layer, project, topology, carrier].join("-"),
      args: [project + "/packages-inbox.spec.ts", "--project", project],
      env: { ...inherited, HARNIX_MODEL: "replay", HARNIX_TOPOLOGY: topology,
        HARNIX_CARRIER: carrier, HARNIX_COVERAGE_GATE: "0" },
    }))));
  }
  if (layer === "sidecar") {
    // Split by capability so a blocked sandbox never hides a working application path.
    return ["native", "sandbox"].flatMap((scope) => carriers.flatMap((carrier) => topologies.map((topology) => ({
      label: [layer, scope, topology, carrier].join("-"),
      scope,
      args: ["api/packages-sidecar.spec.ts", "api/packages-flow.spec.ts", "--project", "api", "--grep",
        scope === "sandbox" ? "@project-sandbox" : "@native-consent"],
      env: { ...inherited, HARNIX_MODEL: "replay", HARNIX_TOPOLOGY: topology,
        HARNIX_CARRIER: carrier, HARNIX_COVERAGE_GATE: "0" },
    }))));
  }
  const project = layer === "browser" ? "ui" : "api";
  const model = layer === "live" || layer === "flash" ? "live" : "replay";
  const row = (topology, carrier) => ({
    label: [project, layer === "flash" ? layer : model, topology, carrier].join("-"),
    args: layer === "flash"
      ? ["api/agix.spec.ts", "api/flow-models.spec.ts", "--project", project, "--grep", "@flash"]
      : ["--project", project],
    env: {
      ...inherited,
      ...(layer === "flash" ? { HARNIX_LIVE_PRIMARY: "ds" } : {}),
      HARNIX_MODEL: model,
      HARNIX_TOPOLOGY: topology,
      HARNIX_CARRIER: carrier,
      HARNIX_COVERAGE_GATE: layer === "api" && carrier === "wasm" ? "1" : "0",
    },
  });
  const runs = topologies.map((t) => row(t, "wasm"));
  // The process carrier only changes package execution behind the wire.
  if (model === "replay") runs.push(row("single_duplex", "process"));
  if (layer === "browser") runs.push(row("split_streams", "process"));
  return runs;
}

export function plan(argv, inherited) {
  inherited = { ...inherited };
  delete inherited.HARNIX_CODEX_SIDECAR;
  if (argv.includes("--codex-sidecar")) {
    if (argv.length !== 1) throw new Error("--codex-sidecar runs one dedicated case and takes no filters");
    return [{ label: "codex-sidecar", args: ["api/packages-sidecar.spec.ts", "--project", "api", "--grep", "two spaces.*unrestricted=true"],
      env: { ...inherited, HARNIX_MODEL: "replay", HARNIX_TOPOLOGY: "single_duplex", HARNIX_CARRIER: "wasm",
        HARNIX_CODEX_SIDECAR: "1", HARNIX_COVERAGE_GATE: "0" } }];
  }
  if (argv[0] === "--matrix") {
    if (argv.length > 2) throw new Error("--matrix runs complete suites and takes no filters");
    return matrix(argv[1], inherited);
  }
  const env = { ...inherited };
  const args = [];
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    if (flag === "--") {
      args.push(...argv.slice(i));
      break;
    }
    if (flag === "--matrix") throw new Error("--matrix must be the only option");
    if (flag === "--live") env.HARNIX_MODEL = "live";
    else if (flag === "--no-model") env.HARNIX_MODEL = "none";
    else if (flag === "--topology") env.HARNIX_TOPOLOGY = choice(flag, argv[++i], topologies);
    else if (flag === "--carrier") env.HARNIX_CARRIER = choice(flag, argv[++i], carriers);
    else if (flag === "--strict") env.HARNIX_REPLAY_STRICT = "1";
    else args.push(flag);
  }
  return [{ env, args }];
}
