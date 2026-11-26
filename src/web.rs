//! Embedded ChronosDB Time-Series Studio UI.
//! Cyan / Teal / Slate telemetry aesthetic with Dark/Light mode toggle, multi-series interactive SVG
//! line/area chart renderer, tag matcher builder, window aggregation selector, live ingestion form,
//! Gorilla XOR compression inspector, Z-Score/EWMA anomaly detection radar, and snapshot backup/restore controls.

pub const STUDIO_HTML: &str = r##"<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>ChronosDB Studio — High-Performance Time-Series & Gorilla Compression Engine</title>
  <style>
    :root[data-theme="dark"] {
      --bg-primary: #070d17;
      --bg-panel: #0d1726;
      --bg-card: #122036;
      --bg-input: #091322;
      --border: #1e3352;
      --text-primary: #e6f1ff;
      --text-secondary: #8ba3c7;
      --accent-cyan: #06b6d4;
      --accent-teal: #14b8a6;
      --accent-emerald: #10b981;
      --accent-amber: #f59e0b;
      --accent-rose: #f43f5e;
      --grid-line: rgba(139, 163, 199, 0.13);
    }
    :root[data-theme="light"] {
      --bg-primary: #f1f5f9;
      --bg-panel: #ffffff;
      --bg-card: #f8fafc;
      --bg-input: #ffffff;
      --border: #cbd5e1;
      --text-primary: #0f172a;
      --text-secondary: #475569;
      --accent-cyan: #0891b2;
      --accent-teal: #0d9488;
      --accent-emerald: #059669;
      --accent-amber: #d97706;
      --accent-rose: #e11d48;
      --grid-line: rgba(71, 85, 105, 0.15);
    }
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, monospace;
      background: var(--bg-primary);
      color: var(--text-primary);
      line-height: 1.5;
      padding-bottom: 40px;
    }
    header {
      background: var(--bg-panel);
      border-bottom: 1px solid var(--border);
      padding: 14px 24px;
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
    }
    .brand {
      display: flex;
      align-items: center;
      gap: 12px;
    }
    .brand-logo {
      width: 36px;
      height: 36px;
      border-radius: 8px;
      background: linear-gradient(135deg, var(--accent-cyan), var(--accent-teal));
      display: flex;
      align-items: center;
      justify-content: center;
      font-weight: 800;
      color: #031525;
      font-size: 18px;
    }
    .brand h1 { font-size: 18px; letter-spacing: 0.4px; }
    .brand span {
      font-size: 12px;
      color: var(--accent-cyan);
      background: rgba(6, 182, 212, 0.14);
      padding: 2px 8px;
      border-radius: 999px;
      border: 1px solid rgba(6, 182, 212, 0.35);
    }
    .header-actions {
      display: flex;
      align-items: center;
      gap: 10px;
    }
    button, select, input, textarea {
      font-family: inherit;
      font-size: 13px;
      color: var(--text-primary);
      background: var(--bg-input);
      border: 1px solid var(--border);
      border-radius: 6px;
      padding: 7px 12px;
      outline: none;
    }
    button {
      cursor: pointer;
      font-weight: 600;
      transition: all 0.15s ease;
    }
    .btn-primary {
      background: linear-gradient(135deg, var(--accent-cyan), var(--accent-teal));
      color: #04131f;
      border: none;
    }
    .btn-primary:hover { opacity: 0.92; }
    .btn-outline:hover { border-color: var(--accent-cyan); }
    .container {
      max-width: 1440px;
      margin: 20px auto;
      padding: 0 20px;
      display: grid;
      gap: 18px;
    }
    .kpi-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
      gap: 14px;
    }
    .kpi-card {
      background: var(--bg-panel);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 14px 18px;
    }
    .kpi-label {
      font-size: 11px;
      text-transform: uppercase;
      letter-spacing: 0.8px;
      color: var(--text-secondary);
    }
    .kpi-val {
      font-size: 24px;
      font-weight: 700;
      margin-top: 4px;
      color: var(--accent-cyan);
    }
    .kpi-sub {
      font-size: 12px;
      color: var(--text-secondary);
      margin-top: 2px;
    }
    .panel {
      background: var(--bg-panel);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 18px;
    }
    .panel-header {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      margin-bottom: 14px;
    }
    .panel-title {
      font-size: 15px;
      font-weight: 700;
      display: flex;
      align-items: center;
      gap: 8px;
    }
    .query-bar {
      display: grid;
      grid-template-columns: 1.2fr 1.6fr 0.9fr 0.9fr auto;
      gap: 10px;
      align-items: end;
      margin-bottom: 16px;
    }
    @media (max-width: 960px) {
      .query-bar { grid-template-columns: 1fr 1fr; }
    }
    .field label {
      display: block;
      font-size: 11px;
      color: var(--text-secondary);
      margin-bottom: 4px;
      text-transform: uppercase;
    }
    .field input, .field select, .field textarea { width: 100%; }
    .chart-box {
      background: var(--bg-card);
      border: 1px solid var(--border);
      border-radius: 8px;
      padding: 12px;
      position: relative;
    }
    svg.ts-chart {
      width: 100%;
      height: 310px;
      display: block;
    }
    .legend {
      display: flex;
      flex-wrap: wrap;
      gap: 14px;
      margin-top: 10px;
      font-size: 12px;
    }
    .legend-item {
      display: flex;
      align-items: center;
      gap: 6px;
      background: var(--bg-panel);
      padding: 4px 10px;
      border-radius: 6px;
      border: 1px solid var(--border);
    }
    .dot {
      width: 10px;
      height: 10px;
      border-radius: 50%;
      display: inline-block;
    }
    .two-col {
      display: grid;
      grid-template-columns: 1.35fr 1fr;
      gap: 18px;
    }
    @media (max-width: 1024px) {
      .two-col { grid-template-columns: 1fr; }
    }
    table {
      width: 100%;
      border-collapse: collapse;
      font-size: 12.5px;
    }
    th, td {
      text-align: left;
      padding: 9px 10px;
      border-bottom: 1px solid var(--border);
    }
    th {
      color: var(--text-secondary);
      font-size: 11px;
      text-transform: uppercase;
      letter-spacing: 0.6px;
    }
    .badge {
      padding: 2px 8px;
      border-radius: 999px;
      font-size: 11px;
      font-weight: 700;
    }
    .badge-cyan { background: rgba(6, 182, 212, 0.15); color: var(--accent-cyan); }
    .badge-emerald { background: rgba(16, 185, 129, 0.15); color: var(--accent-emerald); }
    .badge-amber { background: rgba(245, 158, 11, 0.18); color: var(--accent-amber); }
    .badge-rose { background: rgba(244, 63, 94, 0.18); color: var(--accent-rose); }
    .toast {
      position: fixed;
      bottom: 20px;
      right: 20px;
      background: var(--bg-panel);
      border: 1px solid var(--accent-cyan);
      color: var(--text-primary);
      padding: 10px 16px;
      border-radius: 8px;
      font-size: 13px;
      box-shadow: 0 8px 24px rgba(0,0,0,0.4);
      display: none;
      z-index: 100;
    }
  </style>
</head>
<body>
  <header>
    <div class="brand">
      <div class="brand-logo">C</div>
      <div>
        <h1>ChronosDB Time-Series Studio</h1>
      </div>
      <span>v0.1.0 • Gorilla XOR Engine</span>
    </div>
    <div class="header-actions">
      <input id="apiTokenInput" type="password" placeholder="Optional API Token" style="width:160px;" />
      <button class="btn-outline" onclick="seedDemoData()">⚡ Seed Fresh Telemetry</button>
      <button class="btn-outline" onclick="toggleTheme()">🌗 Theme</button>
      <a href="/metrics" target="_blank" style="text-decoration:none;"><button class="btn-outline">Prometheus /metrics</button></a>
    </div>
  </header>

  <div class="container">
    <!-- KPI Row -->
    <div class="kpi-grid">
      <div class="kpi-card">
        <div class="kpi-label">Active Time Series</div>
        <div class="kpi-val" id="kpiSeries">0</div>
        <div class="kpi-sub">Inverted Tag Indexed</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Stored Data Points</div>
        <div class="kpi-val" id="kpiPoints">0</div>
        <div class="kpi-sub">CRC32 WAL Protected</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Gorilla Compression Ratio</div>
        <div class="kpi-val" id="kpiRatio">1.00x</div>
        <div class="kpi-sub" id="kpiSavings">0.0% space saved</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Storage Footprint</div>
        <div class="kpi-val" id="kpiBytes">0 B</div>
        <div class="kpi-sub" id="kpiRawBytes">Raw: 0 B</div>
      </div>
      <div class="kpi-card">
        <div class="kpi-label">Detected Anomalies</div>
        <div class="kpi-val" id="kpiAnomalies" style="color:var(--accent-amber);">0</div>
        <div class="kpi-sub">Z-Score + EWMA Radar</div>
      </div>
    </div>

    <!-- Query Studio & Multi-Series SVG Chart -->
    <div class="panel">
      <div class="panel-header">
        <div class="panel-title">📈 Interactive Time-Series Query & Rollup Explorer</div>
        <div style="font-size:12px;color:var(--text-secondary);" id="queryMeta">Ready</div>
      </div>
      <div class="query-bar">
        <div class="field">
          <label>Metric Name</label>
          <select id="qMetric" onchange="runQuery()">
            <option value="cpu.usage">cpu.usage</option>
            <option value="memory.used_pct">memory.used_pct</option>
            <option value="http.latency_ms">http.latency_ms</option>
          </select>
        </div>
        <div class="field">
          <label>Tag Matchers (=, !=, =~)</label>
          <input id="qTags" type="text" placeholder="e.g. env=prod,host=~node-.*" value="" />
        </div>
        <div class="field">
          <label>Rollup Aggregation</label>
          <select id="qAgg" onchange="runQuery()">
            <option value="raw">raw (no rollup)</option>
            <option value="avg">avg (mean)</option>
            <option value="min">min</option>
            <option value="max">max</option>
            <option value="sum">sum</option>
            <option value="count">count</option>
            <option value="rate">rate (/sec)</option>
            <option value="p50">p50 (median)</option>
            <option value="p95">p95</option>
            <option value="p99">p99</option>
          </select>
        </div>
        <div class="field">
          <label>Downsample Window</label>
          <select id="qWindow" onchange="runQuery()">
            <option value="10s">10s</option>
            <option value="30s" selected>30s</option>
            <option value="1m">1m</option>
            <option value="5m">5m</option>
            <option value="1h">1h</option>
          </select>
        </div>
        <div>
          <button class="btn-primary" onclick="runQuery()">Run Query</button>
        </div>
      </div>

      <div class="chart-box">
        <svg id="tsChart" class="ts-chart" viewBox="0 0 1000 300" preserveAspectRatio="none"></svg>
        <div class="legend" id="chartLegend"></div>
      </div>
    </div>

    <!-- Two Column: Gorilla Compression Inspector & Live Ingestion -->
    <div class="two-col">
      <div class="panel">
        <div class="panel-header">
          <div class="panel-title">🗜️ Gorilla Delta-of-Delta & XOR Compression Inspector</div>
          <button class="btn-outline" onclick="loadSeries()">Refresh</button>
        </div>
        <div style="overflow-x:auto;">
          <table>
            <thead>
              <tr>
                <th>Series Key</th>
                <th>Points</th>
                <th>Last Value</th>
                <th>Raw / Compressed</th>
                <th>Ratio</th>
                <th>Bits/Pt</th>
              </tr>
            </thead>
            <tbody id="seriesTableBody"></tbody>
          </table>
        </div>
      </div>

      <div class="panel">
        <div class="panel-header">
          <div class="panel-title">⚡ Live Metric Ingestion (Line Protocol / JSON)</div>
        </div>
        <div style="display:grid;gap:10px;">
          <div class="field">
            <label>Quick Sample Builder</label>
            <div style="display:grid;grid-template-columns:1fr 1fr 0.8fr auto;gap:8px;">
              <input id="wMetric" type="text" value="cpu.usage" placeholder="metric" />
              <input id="wTags" type="text" value="host=node-01,env=prod" placeholder="k1=v1,k2=v2" />
              <input id="wVal" type="number" step="0.1" value="84.5" placeholder="value" />
              <button class="btn-primary" onclick="writeSinglePoint()">Ingest Point</button>
            </div>
          </div>
          <div class="field">
            <label>Batch Line Protocol Payload (`metric{k="v"} value [timestamp_ms]`)</label>
            <textarea id="wBatch" rows="4">cpu.usage{host="node-01",env="prod"} 91.4
http.latency_ms{host="node-02",env="prod"} 135.2</textarea>
          </div>
          <div style="display:flex;justify-content:flex-end;">
            <button class="btn-outline" onclick="writeBatchPayload()">Ingest Batch</button>
          </div>
        </div>
      </div>
    </div>

    <!-- Two Column: Anomaly Detection Radar & Admin Backup/Retention -->
    <div class="two-col">
      <div class="panel">
        <div class="panel-header">
          <div class="panel-title">🚨 Z-Score & EWMA Anomaly Detection Radar</div>
          <div style="display:flex;gap:8px;align-items:center;">
            <span style="font-size:12px;color:var(--text-secondary);">Z-Threshold:</span>
            <input id="anomThreshold" type="number" step="0.1" value="2.2" style="width:70px;" />
            <button class="btn-outline" onclick="loadAnomalies()">Scan</button>
          </div>
        </div>
        <div style="overflow-x:auto;">
          <table>
            <thead>
              <tr>
                <th>Series</th>
                <th>Timestamp</th>
                <th>Observed</th>
                <th>EWMA Baseline</th>
                <th>Z-Score</th>
                <th>Classification</th>
              </tr>
            </thead>
            <tbody id="anomalyTableBody"></tbody>
          </table>
        </div>
      </div>

      <div class="panel">
        <div class="panel-header">
          <div class="panel-title">🛡️ Retention Policy, Atomic Snapshot Backup & Audit</div>
        </div>
        <div style="display:grid;gap:12px;">
          <div style="display:flex;gap:8px;align-items:end;">
            <div class="field" style="flex:1;">
              <label>Enforce Retention Window (Purge points older than window)</label>
              <select id="retWindow">
                <option value="1h">Keep last 1 hour (1h)</option>
                <option value="15m">Keep last 15 minutes (15m)</option>
                <option value="5m">Keep last 5 minutes (5m)</option>
                <option value="1m">Keep last 1 minute (1m)</option>
              </select>
            </div>
            <button class="btn-outline" onclick="applyRetention()">Enforce Retention</button>
          </div>

          <div class="field">
            <label>Atomic CRC32 Snapshot Backup / Restore</label>
            <div style="display:flex;gap:8px;margin-bottom:6px;">
              <button class="btn-outline" onclick="exportBackup()">Export Snapshot</button>
              <button class="btn-outline" onclick="restoreBackup()">Restore Snapshot</button>
            </div>
            <textarea id="snapshotBox" rows="4" placeholder="Click 'Export Snapshot' to inspect portable CRC32 WAL frames or paste a snapshot to restore..."></textarea>
          </div>
        </div>
      </div>
    </div>
  </div>

  <div id="toast" class="toast"></div>

  <script>
    const SERIES_COLORS = ["#06b6d4", "#10b981", "#f59e0b", "#ec4899", "#8b5cf6", "#3b82f6"];

    function authHeaders() {
      const tok = document.getElementById("apiTokenInput").value.trim();
      const h = { "Content-Type": "text/plain" };
      if (tok) h["Authorization"] = "Bearer " + tok;
      return h;
    }

    function showToast(msg) {
      const el = document.getElementById("toast");
      el.textContent = msg;
      el.style.display = "block";
      setTimeout(() => { el.style.display = "none"; }, 3200);
    }

    function toggleTheme() {
      const root = document.documentElement;
      const next = root.getAttribute("data-theme") === "dark" ? "light" : "dark";
      root.setAttribute("data-theme", next);
    }

    function formatBytes(bytes) {
      if (bytes < 1024) return bytes + " B";
      return (bytes / 1024).toFixed(2) + " KB";
    }

    async function loadSeries() {
      const res = await fetch("/api/v1/series");
      const data = await res.json();
      document.getElementById("kpiSeries").textContent = data.total_series;
      document.getElementById("kpiPoints").textContent = data.total_points.toLocaleString();
      document.getElementById("kpiRatio").textContent = data.overall_compression_ratio.toFixed(2) + "x";
      document.getElementById("kpiSavings").textContent = data.overall_space_savings_pct.toFixed(1) + "% space saved";
      document.getElementById("kpiBytes").textContent = formatBytes(data.total_compressed_bytes);
      document.getElementById("kpiRawBytes").textContent = "Raw: " + formatBytes(data.total_raw_bytes);

      const select = document.getElementById("qMetric");
      const currentMetric = select.value;
      const metrics = [...new Set(data.series.map(s => s.metric))];
      if (metrics.length > 0) {
        select.innerHTML = metrics.map(m => `<option value="${m}">${m}</option>`).join("");
        if (metrics.includes(currentMetric)) select.value = currentMetric;
      }

      const tbody = document.getElementById("seriesTableBody");
      tbody.innerHTML = data.series.map(s => `
        <tr>
          <td style="font-weight:600;color:var(--accent-cyan);">${s.series_key}</td>
          <td>${s.point_count}</td>
          <td>${s.last_value.toFixed(2)}</td>
          <td>${s.raw_bytes} B → <strong>${s.compressed_bytes} B</strong></td>
          <td><span class="badge badge-emerald">${s.compression_ratio.toFixed(2)}x (${s.space_savings_pct.toFixed(0)}%)</span></td>
          <td>${s.bits_per_point.toFixed(1)} bits</td>
        </tr>
      `).join("");
    }

    async function runQuery() {
      const metric = document.getElementById("qMetric").value;
      const tags = document.getElementById("qTags").value.trim();
      const agg = document.getElementById("qAgg").value;
      const window = document.getElementById("qWindow").value;

      const qs = new URLSearchParams({ metric, tags, agg, window });
      const res = await fetch("/api/v1/query?" + qs.toString());
      const data = await res.json();

      document.getElementById("queryMeta").textContent =
        `Matched ${data.series_count} series • agg=${data.agg} • window=${window}`;
      renderChart(data.series);
    }

    function renderChart(seriesList) {
      const svg = document.getElementById("tsChart");
      const legend = document.getElementById("chartLegend");
      if (!seriesList || seriesList.length === 0) {
        svg.innerHTML = `<text x="500" y="150" text-anchor="middle" fill="var(--text-secondary)">No data points match current query</text>`;
        legend.innerHTML = "";
        return;
      }

      let minTs = Infinity, maxTs = -Infinity, minVal = Infinity, maxVal = -Infinity;
      seriesList.forEach(s => {
        s.points.forEach(([ts, val]) => {
          if (ts < minTs) minTs = ts;
          if (ts > maxTs) maxTs = ts;
          if (val < minVal) minVal = val;
          if (val > maxVal) maxVal = val;
        });
      });

      if (minVal === maxVal) { minVal -= 5; maxVal += 5; }
      const padVal = (maxVal - minVal) * 0.1;
      minVal -= padVal;
      maxVal += padVal;
      const tsSpan = Math.max(1, maxTs - minTs);
      const valSpan = Math.max(1e-6, maxVal - minVal);

      const W = 1000, H = 300, PAD_L = 55, PAD_R = 20, PAD_T = 20, PAD_B = 30;
      const plotW = W - PAD_L - PAD_R;
      const plotH = H - PAD_T - PAD_B;

      let html = "";
      // Horizontal grid lines & Y axis labels
      for (let i = 0; i <= 4; i++) {
        const y = PAD_T + (plotH * i) / 4;
        const v = maxVal - (valSpan * i) / 4;
        html += `<line x1="${PAD_L}" y1="${y}" x2="${W - PAD_R}" y2="${y}" stroke="var(--grid-line)" stroke-width="1" />`;
        html += `<text x="${PAD_L - 8}" y="${y + 4}" text-anchor="end" font-size="11" fill="var(--text-secondary)">${v.toFixed(1)}</text>`;
      }

      // Time axis labels
      for (let i = 0; i <= 4; i++) {
        const x = PAD_L + (plotW * i) / 4;
        const t = new Date(minTs + (tsSpan * i) / 4);
        const label = t.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
        html += `<text x="${x}" y="${H - 8}" text-anchor="middle" font-size="11" fill="var(--text-secondary)">${label}</text>`;
      }

      seriesList.forEach((s, idx) => {
        const color = SERIES_COLORS[idx % SERIES_COLORS.length];
        if (s.points.length === 0) return;
        const coords = s.points.map(([ts, val]) => {
          const x = PAD_L + ((ts - minTs) / tsSpan) * plotW;
          const y = PAD_T + ((maxVal - val) / valSpan) * plotH;
          return [x, y];
        });
        const poly = coords.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
        const firstX = coords[0][0].toFixed(1);
        const lastX = coords[coords.length - 1][0].toFixed(1);
        const baseY = (PAD_T + plotH).toFixed(1);
        const areaPts = `${firstX},${baseY} ${poly} ${lastX},${baseY}`;

        html += `<polygon points="${areaPts}" fill="${color}" fill-opacity="0.08" />`;
        html += `<polyline fill="none" stroke="${color}" stroke-width="2.4" points="${poly}" />`;
        coords.forEach(([x, y]) => {
          html += `<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="2.8" fill="${color}" />`;
        });
      });

      svg.innerHTML = html;
      legend.innerHTML = seriesList.map((s, idx) => {
        const color = SERIES_COLORS[idx % SERIES_COLORS.length];
        return `<div class="legend-item">
          <span class="dot" style="background:${color}"></span>
          <strong>${s.series_key}</strong>
          <span style="color:var(--text-secondary)">min=${s.min.toFixed(1)} avg=${s.avg.toFixed(1)} p95=${s.p95.toFixed(1)} max=${s.max.toFixed(1)} (${s.compression_ratio.toFixed(1)}x)</span>
        </div>`;
      }).join("");
    }

    async function loadAnomalies() {
      const threshold = document.getElementById("anomThreshold").value || "2.2";
      const res = await fetch(`/api/v1/anomalies?threshold=${encodeURIComponent(threshold)}`);
      const data = await res.json();
      document.getElementById("kpiAnomalies").textContent = data.anomaly_count;

      const tbody = document.getElementById("anomalyTableBody");
      if (data.anomalies.length === 0) {
        tbody.innerHTML = `<tr><td colspan="6" style="color:var(--text-secondary);">No anomalies detected above Z=${threshold}</td></tr>`;
        return;
      }
      tbody.innerHTML = data.anomalies.slice(0, 12).map(a => {
        const badgeClass = a.severity === "critical" ? "badge-rose" : "badge-amber";
        const timeStr = new Date(a.timestamp_ms).toLocaleTimeString();
        return `<tr>
          <td style="font-weight:600;">${a.series_key}</td>
          <td>${timeStr}</td>
          <td><strong>${a.value.toFixed(2)}</strong></td>
          <td>${a.expected_ewma.toFixed(2)}</td>
          <td>${a.z_score > 0 ? "+" : ""}${a.z_score.toFixed(2)}σ</td>
          <td><span class="badge ${badgeClass}">${a.severity.toUpperCase()} ${a.kind.toUpperCase()}</span></td>
        </tr>`;
      }).join("");
    }

    async function writeSinglePoint() {
      const metric = document.getElementById("wMetric").value.trim();
      const tags = document.getElementById("wTags").value.trim();
      const val = document.getElementById("wVal").value.trim();
      const line = tags ? `${metric} ${tags} ${val}` : `${metric} ${val}`;
      const res = await fetch("/api/v1/write", {
        method: "POST",
        headers: authHeaders(),
        body: line
      });
      const data = await res.json();
      if (res.ok) {
        showToast(`Ingested point into ${metric} (${data.total_points} total points)`);
        await refreshAll();
      } else {
        showToast("Write error: " + (data.error || res.status));
      }
    }

    async function writeBatchPayload() {
      const payload = document.getElementById("wBatch").value.trim();
      const res = await fetch("/api/v1/write", {
        method: "POST",
        headers: authHeaders(),
        body: payload
      });
      const data = await res.json();
      if (res.ok) {
        showToast(`Ingested ${data.written} points via line protocol`);
        await refreshAll();
      } else {
        showToast("Batch error: " + (data.error || res.status));
      }
    }

    async function applyRetention() {
      const win = document.getElementById("retWindow").value;
      const res = await fetch(`/api/v1/retention?window=${encodeURIComponent(win)}`, {
        method: "POST",
        headers: authHeaders()
      });
      const data = await res.json();
      if (res.ok) {
        showToast(`Retention enforced: purged ${data.purged_points} old points`);
        await refreshAll();
      } else {
        showToast("Retention error: " + (data.error || res.status));
      }
    }

    async function exportBackup() {
      const res = await fetch("/api/v1/admin/backup", { headers: authHeaders() });
      const text = await res.text();
      if (res.ok) {
        document.getElementById("snapshotBox").value = text;
        showToast("Exported CRC32-verified snapshot (" + text.split("\n").length + " lines)");
      } else {
        showToast("Backup failed: " + text);
      }
    }

    async function restoreBackup() {
      const snap = document.getElementById("snapshotBox").value.trim();
      if (!snap) {
        showToast("Paste or export a snapshot first");
        return;
      }
      const res = await fetch("/api/v1/admin/restore", {
        method: "POST",
        headers: authHeaders(),
        body: snap
      });
      const data = await res.json();
      if (res.ok) {
        showToast(`Restored ${data.restored_points} points from snapshot`);
        await refreshAll();
      } else {
        showToast("Restore error: " + (data.error || res.status));
      }
    }

    async function seedDemoData() {
      const res = await fetch("/api/v1/admin/seed", {
        method: "POST",
        headers: authHeaders()
      });
      const data = await res.json();
      if (res.ok) {
        showToast(`Seeded ${data.seeded_points} multi-host telemetry points`);
        await refreshAll();
      } else {
        showToast("Seed error: " + (data.error || res.status));
      }
    }

    async function refreshAll() {
      await loadSeries();
      await runQuery();
      await loadAnomalies();
    }

    window.addEventListener("DOMContentLoaded", refreshAll);
  </script>
</body>
</html>
"##;
