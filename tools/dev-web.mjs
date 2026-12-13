// Runs the loopback station service and the web UI together (no desktop shell).
import { spawn } from "node:child_process";

const run = (cmd, args) => spawn(cmd, args, { stdio: "inherit" });
const children = [
  run("cargo", ["run", "-p", "shackstack-stationd"]),
  run("corepack", ["pnpm", "--filter", "@shackstack/desktop", "dev"]),
];
const stop = () => children.forEach((c) => c.kill("SIGINT"));
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
children.forEach((c) => c.on("exit", stop));
