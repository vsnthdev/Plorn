use std::{
    collections::{BTreeMap, HashMap},
    process::Command,
};

use serde::Deserialize;

const KB: f64 = 1_000.0;
const MB: f64 = 1_000_000.0;
const GB: f64 = 1_000_000_000.0;

#[derive(Debug, Clone, Default)]
pub struct PodUsage {
    pub cpu_used_cores: f64,
    pub memory_used_bytes: f64,
    pub cpu_limit_cores: Option<f64>,
    pub memory_limit_bytes: Option<f64>,
    pub cpu_request_cores: Option<f64>,
    pub memory_request_bytes: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ServiceBox {
    pub namespace: String,
    pub name: String,
    pub service_type: String,
    pub pod_keys: Vec<String>,
    pub cpu_used_cores: f64,
    pub memory_used_bytes: f64,
    /// Sum of container limits, or `None` when any matched container has no limit.
    pub cpu_limit_cores: Option<f64>,
    pub memory_limit_bytes: Option<f64>,
    /// Sum of container requests, or `None` when any matched container has no request.
    pub cpu_request_cores: Option<f64>,
    pub memory_request_bytes: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct ClusterCapacity {
    pub nodes_total: usize,
    pub nodes_ready: usize,
    pub allocatable_cpu_cores: f64,
    pub allocatable_memory_bytes: f64,
    /// Total node usage reported by metrics-server (`/apis/metrics.k8s.io/v1beta1/nodes`).
    pub used_cpu_cores: f64,
    pub used_memory_bytes: f64,
    /// Sum of scheduler requests across every container in every pod
    /// (containers without requests contribute 0, matching scheduler behavior).
    pub requested_cpu_cores: f64,
    pub requested_memory_bytes: f64,
}

impl ClusterCapacity {
    pub fn cpu_fraction(&self) -> f32 {
        ratio(self.used_cpu_cores, self.allocatable_cpu_cores)
    }

    pub fn memory_fraction(&self) -> f32 {
        ratio(self.used_memory_bytes, self.allocatable_memory_bytes)
    }

    /// Safe capacity left to assign: allocatable minus whichever is larger,
    /// current usage or already-requested capacity.
    pub fn cpu_headroom_cores(&self) -> f64 {
        (self.allocatable_cpu_cores - self.used_cpu_cores.max(self.requested_cpu_cores)).max(0.0)
    }

    pub fn memory_headroom_bytes(&self) -> f64 {
        (self.allocatable_memory_bytes - self.used_memory_bytes.max(self.requested_memory_bytes))
            .max(0.0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClusterSnapshot {
    pub context: String,
    pub services: Vec<ServiceBox>,
    pub capacity: ClusterCapacity,
}

impl ClusterSnapshot {
    pub fn namespaces(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for service in &self.services {
            *counts.entry(service.namespace.as_str()).or_default() += 1;
        }
        let mut namespaces: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(namespace, count)| (namespace.to_string(), count))
            .collect();
        namespaces.sort_by(|a, b| {
            namespace_priority(&a.0)
                .cmp(&namespace_priority(&b.0))
                .then_with(|| a.0.cmp(&b.0))
        });
        namespaces
    }
}

fn namespace_priority(namespace: &str) -> u8 {
    match namespace {
        "production" => 0,
        "ingress-nginx" => 1,
        "kube-system" => 2,
        "default" => 3,
        _ => 4,
    }
}

fn ratio(used: f64, total: f64) -> f32 {
    if total > 0.0 {
        (used / total) as f32
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Kubernetes JSON shapes (only the fields needed by the dashboard)
// ---------------------------------------------------------------------------

fn empty_vec<T>() -> Vec<T> {
    Vec::new()
}

#[derive(Deserialize)]
struct KubeList<T> {
    #[serde(default = "empty_vec")]
    items: Vec<T>,
}

#[derive(Deserialize, Default)]
struct ObjectMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: Option<String>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct ServiceItem {
    metadata: ObjectMeta,
    #[serde(default)]
    spec: ServiceSpec,
}

#[derive(Deserialize, Default)]
struct ServiceSpec {
    #[serde(rename = "type", default = "default_service_type")]
    service_type: String,
    #[serde(default)]
    selector: Option<BTreeMap<String, String>>,
}

fn default_service_type() -> String {
    "ClusterIP".to_string()
}

#[derive(Deserialize)]
struct PodItem {
    metadata: ObjectMeta,
    spec: PodSpec,
}

#[derive(Deserialize, Default)]
struct PodSpec {
    #[serde(default)]
    containers: Vec<ContainerSpec>,
}

#[derive(Deserialize, Default)]
struct ContainerSpec {
    #[serde(default)]
    resources: ContainerResources,
}

#[derive(Deserialize, Default)]
struct ContainerResources {
    #[serde(default)]
    requests: Option<ResourceList>,
    #[serde(default)]
    limits: Option<ResourceList>,
}

#[derive(Deserialize, Default)]
struct ResourceList {
    #[serde(default)]
    cpu: Option<String>,
    #[serde(default)]
    memory: Option<String>,
}

#[derive(Deserialize)]
struct PodMetricsList {
    #[serde(default = "empty_vec")]
    items: Vec<PodMetricsItem>,
}

#[derive(Deserialize)]
struct PodMetricsItem {
    metadata: ObjectMeta,
    #[serde(default)]
    containers: Vec<ContainerMetrics>,
}

#[derive(Deserialize, Default)]
struct ContainerMetrics {
    #[serde(default)]
    usage: ResourceUsage,
}

#[derive(Deserialize, Default)]
struct ResourceUsage {
    #[serde(default)]
    cpu: String,
    #[serde(default)]
    memory: String,
}

#[derive(Deserialize)]
struct NodeItem {
    status: NodeStatus,
}

#[derive(Deserialize)]
struct NodeStatus {
    #[serde(default)]
    conditions: Vec<NodeCondition>,
    allocatable: NodeAllocatable,
}

#[derive(Deserialize)]
struct NodeCondition {
    #[serde(rename = "type", default)]
    condition_type: String,
    #[serde(default)]
    status: String,
}

#[derive(Deserialize)]
struct NodeAllocatable {
    #[serde(default)]
    cpu: String,
    #[serde(default)]
    memory: String,
}

#[derive(Deserialize)]
struct NodeMetricsList {
    #[serde(default = "empty_vec")]
    items: Vec<NodeMetricsItem>,
}

#[derive(Deserialize)]
struct NodeMetricsItem {
    #[serde(default)]
    usage: ResourceUsage,
}

// ---------------------------------------------------------------------------
// kubectl fetching
// ---------------------------------------------------------------------------

pub fn current_context() -> String {
    run_kubectl(&["config", "current-context"])
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|_| "unknown-context".to_string())
}

pub fn fetch_cluster_snapshot(context: &str) -> Result<ClusterSnapshot, String> {
    // Five read-only requests in parallel. Raw API endpoints skip kubectl's
    // discovery/table-printing overhead and keep the 1-second cadence light.
    let (services, pods, metrics, nodes, node_metrics) = std::thread::scope(|scope| {
        let services = scope.spawn(|| run_kubectl(&["get", "--raw", "/api/v1/services"]));
        let pods = scope.spawn(|| run_kubectl(&["get", "--raw", "/api/v1/pods"]));
        let metrics =
            scope.spawn(|| run_kubectl(&["get", "--raw", "/apis/metrics.k8s.io/v1beta1/pods"]));
        let nodes = scope.spawn(|| run_kubectl(&["get", "--raw", "/api/v1/nodes"]));
        let node_metrics =
            scope.spawn(|| run_kubectl(&["get", "--raw", "/apis/metrics.k8s.io/v1beta1/nodes"]));
        (
            services.join(),
            pods.join(),
            metrics.join(),
            nodes.join(),
            node_metrics.join(),
        )
    });

    let services_json = services.map_err(|_| "kubectl services request panicked".to_string())??;
    let pods_json = pods.map_err(|_| "kubectl pods request panicked".to_string())??;
    let metrics_json = metrics.map_err(|_| "kubectl metrics request panicked".to_string())??;
    let nodes_json = nodes.map_err(|_| "kubectl nodes request panicked".to_string())??;
    let node_metrics_json =
        node_metrics.map_err(|_| "kubectl node metrics request panicked".to_string())??;

    build_snapshot(
        context,
        &services_json,
        &pods_json,
        &metrics_json,
        &nodes_json,
        &node_metrics_json,
    )
}

fn run_kubectl(args: &[&str]) -> Result<String, String> {
    let binary = std::env::var("KUBECTL_BIN").unwrap_or_else(|_| "kubectl".to_string());
    let output = match Command::new(&binary).args(args).output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Command::new("/usr/local/bin/kubectl")
                .args(args)
                .output()
                .map_err(|error| format!("Failed to run kubectl: {error}"))?
        }
        Err(error) => return Err(format!("Failed to run kubectl: {error}")),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("kubectl {} failed with {}", args.join(" "), output.status)
        } else {
            stderr
        });
    }

    String::from_utf8(output.stdout)
        .map_err(|error| format!("kubectl output was not UTF-8: {error}"))
}

fn sum_resource(
    containers: &[ContainerSpec],
    mut value: impl FnMut(&ContainerResources) -> Option<f64>,
) -> Option<f64> {
    if containers.is_empty() {
        return None;
    }
    let mut total = 0.0;
    for container in containers {
        total += value(&container.resources)?;
    }
    Some(total)
}

fn combine_optional(total: Option<f64>, value: Option<f64>) -> Option<f64> {
    match (total, value) {
        (Some(total), Some(value)) => Some(total + value),
        _ => None,
    }
}

fn build_snapshot(
    context: &str,
    services_json: &str,
    pods_json: &str,
    metrics_json: &str,
    nodes_json: &str,
    node_metrics_json: &str,
) -> Result<ClusterSnapshot, String> {
    let services: KubeList<ServiceItem> = serde_json::from_str(services_json)
        .map_err(|error| format!("Failed to parse Services JSON: {error}"))?;
    let pods: KubeList<PodItem> = serde_json::from_str(pods_json)
        .map_err(|error| format!("Failed to parse Pods JSON: {error}"))?;
    let metrics: PodMetricsList = serde_json::from_str(metrics_json)
        .map_err(|error| format!("Failed to parse metrics JSON: {error}"))?;
    let nodes: KubeList<NodeItem> = serde_json::from_str(nodes_json)
        .map_err(|error| format!("Failed to parse Nodes JSON: {error}"))?;
    let node_metrics: NodeMetricsList = serde_json::from_str(node_metrics_json)
        .map_err(|error| format!("Failed to parse node metrics JSON: {error}"))?;

    let mut capacity = ClusterCapacity {
        nodes_total: nodes.items.len(),
        ..Default::default()
    };
    for node in &nodes.items {
        if node
            .status
            .conditions
            .iter()
            .any(|condition| condition.condition_type == "Ready" && condition.status == "True")
        {
            capacity.nodes_ready += 1;
        }
        capacity.allocatable_cpu_cores += parse_cpu_quantity(&node.status.allocatable.cpu);
        capacity.allocatable_memory_bytes += parse_memory_quantity(&node.status.allocatable.memory);
    }
    for metric in &node_metrics.items {
        capacity.used_cpu_cores += parse_cpu_quantity(&metric.usage.cpu);
        capacity.used_memory_bytes += parse_memory_quantity(&metric.usage.memory);
    }

    let mut pod_usage: HashMap<String, PodUsage> = HashMap::new();
    for pod in &pods.items {
        let namespace = pod
            .metadata
            .namespace
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let containers = &pod.spec.containers;
        // Scheduler requests: every container contributes its defined requests
        // (missing requests count as zero), across all pods in all namespaces.
        capacity.requested_cpu_cores += containers
            .iter()
            .filter_map(|container| container.resources.requests.as_ref()?.cpu.as_deref())
            .map(parse_cpu_quantity)
            .sum::<f64>();
        capacity.requested_memory_bytes += containers
            .iter()
            .filter_map(|container| container.resources.requests.as_ref()?.memory.as_deref())
            .map(parse_memory_quantity)
            .sum::<f64>();
        let cpu_limit_cores = sum_resource(containers, |resources| {
            resources
                .limits
                .as_ref()?
                .cpu
                .as_deref()
                .map(parse_cpu_quantity)
        });
        let memory_limit_bytes = sum_resource(containers, |resources| {
            resources
                .limits
                .as_ref()?
                .memory
                .as_deref()
                .map(parse_memory_quantity)
        });
        let cpu_request_cores = sum_resource(containers, |resources| {
            resources
                .requests
                .as_ref()?
                .cpu
                .as_deref()
                .map(parse_cpu_quantity)
        });
        let memory_request_bytes = sum_resource(containers, |resources| {
            resources
                .requests
                .as_ref()?
                .memory
                .as_deref()
                .map(parse_memory_quantity)
        });
        pod_usage.insert(
            format!("{namespace}/{}", pod.metadata.name),
            PodUsage {
                cpu_used_cores: 0.0,
                memory_used_bytes: 0.0,
                cpu_limit_cores,
                memory_limit_bytes,
                cpu_request_cores,
                memory_request_bytes,
            },
        );
    }
    for metric in metrics.items {
        let namespace = metric
            .metadata
            .namespace
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let Some(usage) = pod_usage.get_mut(&format!("{namespace}/{}", metric.metadata.name))
        else {
            continue;
        };
        for container in metric.containers {
            usage.cpu_used_cores += parse_cpu_quantity(&container.usage.cpu);
            usage.memory_used_bytes += parse_memory_quantity(&container.usage.memory);
        }
    }

    let mut service_boxes = Vec::with_capacity(services.items.len());
    for service in services.items {
        let namespace = service
            .metadata
            .namespace
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let selector = service.spec.selector.unwrap_or_default();
        let mut pod_keys = Vec::new();
        if !selector.is_empty() {
            for pod in &pods.items {
                let pod_namespace = pod.metadata.namespace.as_deref().unwrap_or("default");
                if pod_namespace == namespace
                    && selector
                        .iter()
                        .all(|(key, value)| pod.metadata.labels.get(key) == Some(value))
                {
                    pod_keys.push(format!("{namespace}/{}", pod.metadata.name));
                }
            }
        }

        let has_pods = !pod_keys.is_empty();
        let mut cpu_used_cores = 0.0;
        let mut memory_used_bytes = 0.0;
        // Limits/requests are only reported when every matched container defines
        // them; a single unbounded container makes the service total unbounded.
        let mut cpu_limit_cores = has_pods.then_some(0.0);
        let mut memory_limit_bytes = has_pods.then_some(0.0);
        let mut cpu_request_cores = has_pods.then_some(0.0);
        let mut memory_request_bytes = has_pods.then_some(0.0);
        for key in &pod_keys {
            if let Some(pod) = pod_usage.get(key) {
                cpu_used_cores += pod.cpu_used_cores;
                memory_used_bytes += pod.memory_used_bytes;
                cpu_limit_cores = combine_optional(cpu_limit_cores, pod.cpu_limit_cores);
                memory_limit_bytes = combine_optional(memory_limit_bytes, pod.memory_limit_bytes);
                cpu_request_cores = combine_optional(cpu_request_cores, pod.cpu_request_cores);
                memory_request_bytes =
                    combine_optional(memory_request_bytes, pod.memory_request_bytes);
            } else {
                cpu_limit_cores = None;
                memory_limit_bytes = None;
                cpu_request_cores = None;
                memory_request_bytes = None;
            }
        }

        service_boxes.push(ServiceBox {
            namespace,
            name: service.metadata.name,
            service_type: service.spec.service_type,
            pod_keys,
            cpu_used_cores,
            memory_used_bytes,
            cpu_limit_cores,
            memory_limit_bytes,
            cpu_request_cores,
            memory_request_bytes,
        });
    }

    service_boxes.sort_by(|a, b| {
        namespace_priority(&a.namespace)
            .cmp(&namespace_priority(&b.namespace))
            .then_with(|| a.namespace.cmp(&b.namespace))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(ClusterSnapshot {
        context: context.to_string(),
        services: service_boxes,
        capacity,
    })
}

// ---------------------------------------------------------------------------
// Kubernetes quantity parsing and display formatting
// ---------------------------------------------------------------------------

pub fn parse_cpu_quantity(quantity: &str) -> f64 {
    let quantity = quantity.trim();
    if quantity.is_empty() {
        return 0.0;
    }
    let (number, multiplier) = if let Some(value) = quantity.strip_suffix('n') {
        (value, 1e-9)
    } else if let Some(value) = quantity.strip_suffix('u') {
        (value, 1e-6)
    } else if let Some(value) = quantity.strip_suffix('m') {
        (value, 1e-3)
    } else if let Some(value) = quantity.strip_suffix('k') {
        (value, 1e3)
    } else {
        (quantity, 1.0)
    };
    number
        .parse::<f64>()
        .map(|value| value * multiplier)
        .unwrap_or(0.0)
}

pub fn parse_memory_quantity(quantity: &str) -> f64 {
    let quantity = quantity.trim();
    if quantity.is_empty() {
        return 0.0;
    }
    const SUFFIXES: [(&str, f64); 15] = [
        ("Ki", 1024.0),
        ("Mi", 1024.0 * 1024.0),
        ("Gi", 1024.0 * 1024.0 * 1024.0),
        ("Ti", 1_099_511_627_776.0),
        ("Pi", 1_125_899_906_842_624.0),
        ("Ei", 1_152_921_504_606_846_976.0),
        ("k", 1e3),
        ("K", 1e3),
        ("M", 1e6),
        ("G", 1e9),
        ("T", 1e12),
        ("P", 1e15),
        ("E", 1e18),
        ("m", 1e-3),
        ("", 1.0),
    ];
    for (suffix, multiplier) in SUFFIXES {
        let number = if suffix.is_empty() {
            quantity
        } else if let Some(value) = quantity.strip_suffix(suffix) {
            value
        } else {
            continue;
        };
        if let Ok(value) = number.parse::<f64>() {
            return value * multiplier;
        }
    }
    0.0
}

pub fn format_with_commas(value: f64) -> String {
    let digits = value.round().max(0.0) as i64;
    let raw = digits.to_string();
    let mut formatted = String::with_capacity(raw.len() + raw.len() / 3);
    for (index, ch) in raw.chars().enumerate() {
        if index > 0 && (raw.len() - index) % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(ch);
    }
    formatted
}

pub fn format_cpu_used(cores: f64) -> String {
    let millis = (cores * 1000.0).max(0.0);
    if cores <= 0.0 {
        "0m".to_string()
    } else if millis < 0.05 {
        "<0.1m".to_string()
    } else if millis < 100.0 {
        format!("{millis:.1}m")
    } else {
        format!("{}m", format_with_commas(millis))
    }
}

pub fn format_cpu_limit(cores: f64) -> String {
    let millis = (cores * 1000.0).max(0.0);
    if (millis.fract()).abs() < 0.05 {
        format!("{millis:.0}m")
    } else {
        format!("{millis:.1}m")
    }
}

/// Formats cluster-level CPU values in whole cores, e.g. `5.70 cores`.
pub fn format_cpu_cores(cores: f64) -> String {
    if cores <= 0.0 {
        "0.00 cores".to_string()
    } else if cores < 0.005 {
        "<0.01 cores".to_string()
    } else {
        format!("{cores:.2} cores")
    }
}

pub fn format_memory_used(bytes: f64) -> String {
    if bytes <= 0.0 {
        return "0 MB".to_string();
    }
    if bytes >= GB {
        format!("{:.2} GB", bytes / GB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes / KB)
    } else {
        format!("{bytes:.0} B")
    }
}

pub fn format_memory_total(bytes: f64) -> String {
    if bytes <= 0.0 {
        "—".to_string()
    } else if bytes >= GB {
        format!("{:.2} GB", bytes / GB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes / KB)
    } else {
        format!("{bytes:.0} B")
    }
}

pub fn format_percent(fraction: f32) -> String {
    let percent = fraction * 100.0;
    if percent <= 0.0 {
        "0.0%".to_string()
    } else if percent < 0.05 {
        "<0.1%".to_string()
    } else {
        format!("{percent:.1}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

    #[test]
    fn parses_kubernetes_cpu_quantities() {
        assert!((parse_cpu_quantity("250m") - 0.25).abs() < 1e-9);
        assert!((parse_cpu_quantity("2") - 2.0).abs() < 1e-9);
        assert!((parse_cpu_quantity("40331871n") - 0.040331871).abs() < 1e-9);
        assert!((parse_cpu_quantity("1500000u") - 1.5).abs() < 1e-9);
        assert_eq!(parse_cpu_quantity(""), 0.0);
    }

    #[test]
    fn parses_kubernetes_memory_quantities() {
        assert!((parse_memory_quantity("1024Ki") - 1024.0 * 1024.0).abs() < 1e-3);
        assert!((parse_memory_quantity("3002Mi") - 3002.0 * 1024.0 * 1024.0).abs() < 1.0);
        assert!((parse_memory_quantity("1Gi") - 1024.0 * 1024.0 * 1024.0).abs() < 1.0);
        assert!((parse_memory_quantity("1G") - 1_000_000_000.0).abs() < 1.0);
        assert_eq!(parse_memory_quantity("42"), 42.0);
        assert_eq!(parse_memory_quantity(""), 0.0);
    }

    #[test]
    fn formats_display_values() {
        assert_eq!(format_cpu_used(0.1424), "142m");
        assert_eq!(format_cpu_used(0.002), "2.0m");
        assert_eq!(format_cpu_used(0.0000004), "<0.1m");
        assert_eq!(format_cpu_used(0.0), "0m");
        assert_eq!(format_cpu_limit(0.5), "500m");
        assert_eq!(format_cpu_limit(1.0), "1000m");
        assert_eq!(format_cpu_limit(1.25), "1250m");
        assert_eq!(format_cpu_cores(5.7), "5.70 cores");
        assert_eq!(format_cpu_cores(0.346), "0.35 cores");
        assert_eq!(format_cpu_cores(0.001), "<0.01 cores");
        assert_eq!(format_cpu_cores(0.0), "0.00 cores");
        assert_eq!(format_memory_used(49_200_000.0), "49.2 MB");
        assert_eq!(format_memory_used(1_060_000_000.0), "1.06 GB");
        assert_eq!(format_memory_used(512_000.0), "512.0 KB");
        assert_eq!(format_memory_used(0.0), "0 MB");
        assert_eq!(format_memory_total(3_150_000_000.0), "3.15 GB");
        assert_eq!(format_memory_total(512_000_000.0), "512.0 MB");
        assert_eq!(format_memory_total(1_500_000.0), "1.5 MB");
        assert_eq!(format_percent(0.143), "14.3%");
        assert_eq!(format_percent(0.0002), "<0.1%");
        assert_eq!(format_percent(0.0), "0.0%");
        assert_eq!(format_with_commas(1060.4), "1,060");
    }

    #[test]
    fn headroom_accounts_for_both_usage_and_requests() {
        let capacity = ClusterCapacity {
            allocatable_cpu_cores: 4.0,
            used_cpu_cores: 0.5,
            requested_cpu_cores: 1.5,
            allocatable_memory_bytes: 100.0,
            used_memory_bytes: 20.0,
            requested_memory_bytes: 10.0,
            ..Default::default()
        };
        assert_eq!(capacity.cpu_headroom_cores(), 2.5);
        assert_eq!(capacity.memory_headroom_bytes(), 80.0);
    }

    #[test]
    fn aggregates_services_requests_and_cluster_capacity() {
        let services_json = r#"{
            "items": [
                {"metadata": {"name": "api", "namespace": "production"},
                 "spec": {"type": "ClusterIP", "selector": {"app": "api"}}},
                {"metadata": {"name": "kubernetes", "namespace": "default"},
                 "spec": {"type": "ClusterIP"}},
                {"metadata": {"name": "api-metrics", "namespace": "production"},
                 "spec": {"type": "ClusterIP", "selector": {"app": "api"}}},
                {"metadata": {"name": "open", "namespace": "staging"},
                 "spec": {"type": "ClusterIP", "selector": {"app": "open"}}}
            ]
        }"#;
        let pods_json = r#"{
            "items": [
                {"metadata": {"name": "api-1", "namespace": "production", "labels": {"app": "api"}},
                 "spec": {"containers": [
                    {"name": "app", "resources": {
                        "limits": {"cpu": "250m", "memory": "100Mi"},
                        "requests": {"cpu": "100m", "memory": "40Mi"}}},
                    {"name": "sidecar", "resources": {
                        "limits": {"cpu": "50m", "memory": "20Mi"},
                        "requests": {"cpu": "25m", "memory": "10Mi"}}}
                 ]}},
                {"metadata": {"name": "api-2", "namespace": "production", "labels": {"app": "api"}},
                 "spec": {"containers": [
                    {"name": "app", "resources": {
                        "limits": {"cpu": "100m", "memory": "50Mi"},
                        "requests": {"cpu": "50m", "memory": "20Mi"}}}
                 ]}},
                {"metadata": {"name": "open-1", "namespace": "staging", "labels": {"app": "open"}},
                 "spec": {"containers": [{"name": "app"}]}},
                {"metadata": {"name": "other", "namespace": "production", "labels": {"app": "other"}},
                 "spec": {"containers": [
                    {"name": "app", "resources": {"limits": {"cpu": "2", "memory": "1Gi"}}}
                 ]}}
            ]
        }"#;
        let metrics_json = r#"{
            "items": [
                {"metadata": {"name": "api-1", "namespace": "production"},
                 "containers": [{"usage": {"cpu": "250m", "memory": "100Mi"}},
                                {"usage": {"cpu": "50m", "memory": "20Mi"}}]},
                {"metadata": {"name": "api-2", "namespace": "production"},
                 "containers": [{"usage": {"cpu": "100m", "memory": "50Mi"}}]},
                {"metadata": {"name": "open-1", "namespace": "staging"},
                 "containers": [{"usage": {"cpu": "50m", "memory": "25Mi"}}]},
                {"metadata": {"name": "other", "namespace": "production"},
                 "containers": [{"usage": {"cpu": "10m", "memory": "5Mi"}}]}
            ]
        }"#;

        let nodes_json = r#"{
            "items": [
                {"status": {"conditions": [{"type": "Ready", "status": "True"}],
                            "allocatable": {"cpu": "2", "memory": "4Gi"}}},
                {"status": {"conditions": [{"type": "Ready", "status": "False"}],
                            "allocatable": {"cpu": "1900m", "memory": "3000Mi"}}}
            ]
        }"#;
        let node_metrics_json = r#"{
            "items": [
                {"usage": {"cpu": "500m", "memory": "1Gi"}},
                {"usage": {"cpu": "250m", "memory": "512Mi"}}
            ]
        }"#;

        let snapshot = build_snapshot(
            "test-context",
            services_json,
            pods_json,
            metrics_json,
            nodes_json,
            node_metrics_json,
        )
        .unwrap();

        assert_eq!(snapshot.context, "test-context");
        assert_eq!(snapshot.services.len(), 4);

        let api = snapshot
            .services
            .iter()
            .find(|service| service.name == "api")
            .unwrap();
        assert_eq!(api.namespace, "production");
        assert_eq!(api.pod_keys.len(), 2);
        assert!((api.cpu_used_cores - 0.4).abs() < 1e-9);
        assert!((api.memory_used_bytes - 170.0 * MIB).abs() < 1.0);
        assert!((api.cpu_limit_cores.unwrap() - 0.4).abs() < 1e-9);
        assert!((api.memory_limit_bytes.unwrap() - 170.0 * MIB).abs() < 1.0);
        assert!((api.cpu_request_cores.unwrap() - 0.175).abs() < 1e-9);
        assert!((api.memory_request_bytes.unwrap() - 70.0 * MIB).abs() < 1.0);

        let open = snapshot
            .services
            .iter()
            .find(|service| service.name == "open")
            .unwrap();
        assert_eq!(open.pod_keys.len(), 1);
        assert!((open.cpu_used_cores - 0.05).abs() < 1e-9);
        assert!((open.memory_used_bytes - 25.0 * MIB).abs() < 1.0);
        assert_eq!(open.cpu_limit_cores, None);
        assert_eq!(open.memory_limit_bytes, None);
        assert_eq!(open.cpu_request_cores, None);
        assert_eq!(open.memory_request_bytes, None);

        let control_plane = snapshot
            .services
            .iter()
            .find(|service| service.name == "kubernetes")
            .unwrap();
        assert!(control_plane.pod_keys.is_empty());
        assert_eq!(control_plane.cpu_used_cores, 0.0);
        assert_eq!(control_plane.cpu_limit_cores, None);
        assert_eq!(control_plane.memory_limit_bytes, None);

        // Cluster-wide capacity: nodes, allocatable totals, node usage, and
        // scheduler requests summed across every pod (missing requests = 0).
        let capacity = &snapshot.capacity;
        assert_eq!(capacity.nodes_total, 2);
        assert_eq!(capacity.nodes_ready, 1);
        assert!((capacity.allocatable_cpu_cores - 3.9).abs() < 1e-9);
        assert!((capacity.allocatable_memory_bytes - (4.0 * GIB + 3000.0 * MIB)).abs() < 1.0);
        assert!((capacity.used_cpu_cores - 0.75).abs() < 1e-9);
        assert!((capacity.used_memory_bytes - (GIB + 512.0 * MIB)).abs() < 1.0);
        assert!((capacity.requested_cpu_cores - 0.175).abs() < 1e-9);
        assert!((capacity.requested_memory_bytes - 70.0 * MIB).abs() < 1.0);
        assert!((capacity.cpu_headroom_cores() - 3.15).abs() < 1e-9);
        assert!((capacity.memory_headroom_bytes() - (3.0 * GIB + 2488.0 * MIB)).abs() < 1.0);
    }
}
