# Release performance checks

CI compares System and Bundled with the same editions from the highest stable release below the version in Cargo.toml. The [baseline script](../.github/scripts/fetch-baseline.sh) skips drafts, prereleases and the candidate itself. It verifies the signature on SHA256SUMS against the release workflow and tag, then checks each download. Each edition uses the same machine, Xvfb display, Mesa lavapipe driver and DwarFS image with 4,096 small files across 64 folders.

Each run starts a new process with a private configuration. After one warmup per binary, the test alternates launch order for five rounds and compares the medians. A candidate fails a metric only if the median increases by **both** limits below.

| Metric | Measurement | Relative increase | Absolute increase |
| --- | --- | ---: | ---: |
| `open_ms` | Launch to a visible process window and successful tree load recorded in the recent image list | 50% | 250 ms |
| `rss_mib` | Studio's resident memory 750 ms after opening the image | 25% | 32 MiB |
| `peak_rss_mib` | Studio's Linux resident memory high-water mark through the same point | 25% | 32 MiB |

The initial limits allow for runner noise. A crash or failure to open the image within 25 seconds fails the check. Review the raw runs in `performance.json` before adjusting a threshold. The report includes the reference tag, binary hashes, warmups, measured runs, medians and failed metrics. Check the reference tag before comparing results from different CI runs.

Measurements include UPX startup and software rendering. The memory figures cover the Studio process, including shared pages, and exclude child processes, Xvfb and dedicated GPU memory. File and shader caches can remain warm across launches. This workload does not measure compression throughput, frame latency or system-wide peak memory. See [the instrumented UI benchmark](../scripts/benchmark-ui.py) for separate rendering experiments.

## Repeat a comparison

Use an isolated Linux x86-64 runner with the [desktop test environment](../.github/actions/setup/action.yml), Python 3, curl, coreutils, jq, Cosign and an authenticated GitHub CLI. From the candidate checkout, fetch the reference into a new directory. Pass both trusted candidate `.bin` downloads in a separate directory. The benchmark writes its report in the working directory.

```sh
.github/scripts/fetch-baseline.sh previous
bash .github/scripts/test-performance.sh /path/to/candidate-downloads previous
```
