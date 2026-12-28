const bytes = require("node:fs").readFileSync(process.argv[1]);
const binary = new WebAssembly.Module(bytes);
process.exitCode = new WebAssembly.Instance(binary).exports.main(0, 0);
