# Kubernetes Services Dashboard in GPUI

A native desktop dashboard written in Rust with [GPUI](https://gpui.rs) that reads live data from Kubernetes via `kubectl` and [metrics-server](https://github.com/kubernetes-sigs/metrics-server).

The main window shows **one card per Kubernetes Service** in a responsive grid. Each card shows the service's namespace, type, matched pod count, and two live resource bars:

- **CPU** — usage summed across all containers in the service's pods, versus the **sum of container CPU limits** for those pods. When any matched container has no CPU limit, the total is shown as `no limit` (with the request as a secondary detail) instead of inventing a ceiling.
- **MEM** — memory usage summed across all containers in the service's pods, versus the **sum of container memory limits**. When any matched container has no memory limit, the total is shown as `no limit` (with the request as a secondary detail).

## Run it

```sh
cargo run
```

Requirements:

- `kubectl` on `PATH` (or set `KUBECTL_BIN=/path/to/kubectl`) with a working current context.
- A cluster with metrics-server available (`kubectl top pods -A` works).
- Rust `1.100.0` (selected automatically by `rust-toolchain.toml`).

The dashboard refreshes automatically every second (fixed-rate scheduling, so fetch time counts toward the interval) while the window is open. Use the vertical three-dot menu in the top-right corner to filter the grid by namespace (`All`, `production`, `ingress-nginx`, `kube-system`, `default`). If a refresh fails, the last good data stays on screen and the status line reports the error while the app keeps retrying every second.

## UI behavior

- **Solid black background** with no decorative backdrop.
- **Neutral cards**: service cards use the same subtle white-on-black gradient as the summary cards — no blue fill or shadow.
- **Accurate caps and requests**: bars always represent `used / limit`. A small tick on the bar marks the resource **request** relative to the limit. For services without limits, the card shows `used / no limit · req <request>` and an empty bar with no percentage.
- **Summary cards**: workload CPU/memory cards show a finite total and percentage only when every matched pod has a limit for that resource; otherwise they show total usage plus `N of M pods have CPU/memory limits`.
- **Decimal memory units**: all memory values are displayed in KB, MB, or GB (powers of 1000), never MiB/GiB. For example, a container using `1060Mi` is shown as `1.11 GB`.
- **Compact top status line**: cluster context and refresh status only — no app branding.
- **Vertical three-dot namespace menu**: inset equally from the top and right window edges, with no background or border treatment. The dots brighten to white on hover. The dropdown uses a monochrome black/white theme (neutral dark gradient panel, white selected row/text/checkmark, neutral gray counts) while keeping each namespace's colored dot. The menu lists `All` plus each namespace with its service count. Clicking the trigger or anywhere outside closes it.
- **Persistent namespace selection**: choosing a namespace writes `current_namespace` to `~/.kubernetes-dashboard/config.yaml` (resolved cross-platform via the user's home directory). On launch the saved namespace is selected automatically; selecting `All` stores `all`. If a saved namespace no longer exists in the cluster, the app falls back to `all` and updates the file. The directory and YAML file (4-space indented) are created on first launch:

```yaml
    current_namespace: production
```
- **Responsive layout** driven by `Window::viewport_size()`:
  - Grid columns adapt between 2, 3, and 4 columns based on available width (minimum card width ~320 px).
  - Summary cards switch between 4 columns (wide) and 2×2 (narrow).
  - When content exceeds the window height, all analytics content (summary cards and service cards) scrolls in one inner scroll region; nothing analytics-related is sticky.
  - A fixed top bar (cluster status, traffic lights, and three-dot menu) floats above that scrolling content over a dark top-down fade: nearly opaque behind the bar, easing to fully clear about 68 px down. Content scrolls underneath so the status line, traffic lights, and menu dots remain legible.
- **Resizable window** with a native minimum content size of **760 × 560** px. Default size is 1280 × 730.
- **macOS custom titlebar**: the native title bar is transparent and hidden behind the app content; only the standard red/yellow/green traffic-light buttons remain at the top-left. The top bar acts as the window drag region.
- Loading skeleton cards on first connect; error panel with retry status if the cluster is unreachable.

## How the data is computed

Every refresh runs the following read-only requests in parallel on a background executor so the UI stays responsive. The current context is read once at startup; the three data requests run concurrently through raw API endpoints (skipping `kubectl` discovery/formatting overhead) and are joined before parsing:

| Data | Command |
| --- | --- |
| Current context (once at startup) | `kubectl config current-context` |
| Services + selectors | `kubectl get --raw /api/v1/services` |
| Pods + labels + container resources | `kubectl get --raw /api/v1/pods` |
| Container usage | `kubectl get --raw /apis/metrics.k8s.io/v1beta1/pods` |

### Refresh cost at 1 second

Measured against `do-sgp1-production` (22 pods, 12 services, 3 nodes):

| Request | Wall time | CPU time per call | Payload |
| --- | --- | --- | --- |
| Services (`/api/v1/services`) | ~0.34 s | ~0.11–0.13 s | ~21 KB |
| Pods (`/api/v1/pods`) | ~0.37–0.44 s | ~0.12–0.18 s | ~300 KB |
| Metrics (`/apis/metrics.k8s.io/v1beta1/pods`) | ~0.26–0.30 s | ~0.10 s | ~10 KB |

- Running the three requests in parallel takes about **0.37–0.44 s wall time**, so a 1-second fixed-rate cadence is sustainable here without overlapping polls.
- Combined `kubectl` CPU cost is roughly **0.3–0.4 CPU-seconds per refresh** (about a third of one core continuously, on top of ~2–3% for the GPUI process in a debug build); network traffic is ~330 KB/s of JSON.
- Compared with 5-second polling, that is 5× the process launches, CPU, and API-server requests. Large clusters will scale linearly with pod count because `/api/v1/pods` returns full pod specs each second.
- `metrics-server` in this cluster runs with `--metric-resolution=15s`, so actual CPU/memory samples only change about every 15 seconds; 1-second polling makes topology changes and error recovery faster and picks up metrics as soon as they refresh, but many polls return unchanged usage numbers. If lower overhead is needed later, poll metrics every 1 s and topology every 5–15 s, or move to Kubernetes watch/informers via a native client.

For each Service:

1. Pods in the same namespace matching **all** of the Service's selector labels are collected. Services without a selector (such as the built-in `default/kubernetes` Service) show "no matching pods".
2. **Used** CPU/memory is the sum of every container's usage from the metrics-server `pods` endpoint.
3. **Limit (total)** is the sum of `resources.limits` across every container in the matched pods. If **any** matched container omits a limit, the service is treated as having no effective ceiling for that resource (`no limit`), because that container can exceed any partial sum. Pod-level limits are only finite when all containers define them.
4. **Request** is aggregated the same way. Requests are a scheduling floor, not a ceiling — usage may legitimately exceed them. They appear as a tick on the bar when a limit exists, or as `req …` text when no limit exists.
5. Kubernetes quantities are parsed into canonical bytes/cores (so `Ki`, `Mi`, `Gi`, `K`, `M`, `G` inputs are all handled), then memory is rendered in decimal SI units: `KB` (1,000 bytes), `MB` (1,000,000 bytes), and `GB` (1,000,000,000 bytes). CPU is shown in millicores (`m`).

### Notes on the current cluster (`do-sgp1-production`)

- 12 Services across 4 namespaces; 11 of the cluster's 22 pods are matched by Service selectors.
- Some Services intentionally share backing pods and therefore show identical usage (they are still separate Service boxes):
  - `ingress-nginx-controller` and `ingress-nginx-controller-admission` both select the ingress controller pod.
  - `cilium-agent`, `hubble-metrics`, and `hubble-peer` all select the three Cilium pods.
- Top summary cards deduplicate shared pods, so those pods are counted once in the aggregate totals. Aggregate limit totals and percentages appear only when every unique matched pod in the current filter has that limit; otherwise the cards show total usage and how many matched pods are actually limited.
- Current limit coverage: `glacier` and `volt` define both CPU and memory limits; `kube-dns` defines only a memory limit; the remaining managed add-ons and the selector-less `kubernetes` Service have no complete limits, so their cards show `no limit`.

## Project layout

```text
.
├── Cargo.toml            # gpui + gpui_platform + serde/serde_json + dirs
├── Cargo.lock            # reproducible dependency versions
├── rust-toolchain.toml   # Rust 1.100.0
├── README.md
└── src/
    ├── main.rs           # GPUI view, responsive layout, top fade, menu, polling, filter state
    ├── cluster.rs        # kubectl calls, JSON parsing, selector matching, limits/requests, formatting, tests
    └── config.rs         # ~/.kubernetes-dashboard/config.yaml persistence + tests
```

## Verification

```sh
cargo test
cargo fmt --check
cargo build
```

- 7 unit tests cover Kubernetes quantity parsing, display formatting, Service→Pod selector matching/aggregation (including shared selectors, limits/requests, and deduplicated summaries), and config YAML persistence/defaulting.
- Verified the 1-second refresh loop live against `do-sgp1-production` using the parallel raw API requests.
- Verified persistence live: first launch created `~/.kubernetes-dashboard/config.yaml`; selecting `production` wrote `    current_namespace: production`; relaunching restored the `production` filter automatically; selecting `All` wrote `    current_namespace: all`.
- Manually verified live against `do-sgp1-production`:
  - default 1280×730 window → 3-column grid, 4-column summary;
  - resized to 840×611 → 2-column grid, 2×2 summary, vertical scrolling works;
  - resized to 1438×780 → 4-column grid;
  - resized below 760×560 → window is clamped to the minimum size;
  - namespace menu opens from the top-right corner, selections filter the grid, and the trigger/outside click closes it.

## Machine/setup notes

- **Rust 1.100.0:** `gpui-macros 0.3.0` uses `str::trim_prefix`, which requires Rust 1.100. The project pins `1.100.0` in `rust-toolchain.toml`.
- **Metal shaders:** `gpui_platform` is built with `font-kit` and `runtime_shaders`, so it runs on this machine with only Command Line Tools installed (no full Xcode/Metal compiler). With full Xcode installed, `runtime_shaders` can be removed from `Cargo.toml`.
- **Platforms:** macOS is the tested target. `gpui`/`gpui_platform` support Windows and Linux too; on non-macOS targets the window uses a normal titlebar and the `kubectl` polling layer remains cross-platform.

## Possible next steps

- Add a requests-vs-limits toggle or show request utilization percentages explicitly.
- Add per-service detail view: pod list, container breakdown, individual container limits/requests, restart counts, and endpoints.
- Surface workloads not exposed by any Service (CSI, node agents, etc.).
- Add sorting, search, or alerts when a service exceeds a usage threshold.

## Sources

- [GPUI homepage](https://gpui.rs/) · [GPUI docs](https://gpui.rs/docs/) · [GPUI custom painting example](https://github.com/zed-industries/gpui/blob/main/crates/gpui/examples/painting.rs) · [GPUI popover example](https://github.com/zed-industries/gpui/blob/main/crates/gpui/examples/popover.rs)
- [metrics-server](https://github.com/kubernetes-sigs/metrics-server) · [kubectl top](https://kubernetes.io/docs/reference/kubectl/generated/kubectl_top/)
- [Kubernetes resource quantities](https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/quantity/)
