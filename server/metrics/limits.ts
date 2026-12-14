import type { ToolCategory } from '../protocol.ts';

// Claude JSONL, 2026-12-12, unique tool_use IDs paired within a file. n / p50 / p95 / p99 (ms).
// Roughly twice p99 rounded up, with a 30s floor for small tools.
export const limits: Record<ToolCategory, number | null> = {
  browser:   185_000, //  9075    2108    29350    91566
  build:     625_000, //  2741    6802   168783   311920
  devserver: 160_000, //   635     183    21867    79952
  capture:    30_000, //   787     339     2375    11573
  // Foreground subagents legitimately run for many minutes; p99 alone would flag them.
  agent:   1_200_000, //  1906      96     5776   121388
  shell:     355_000, // 36062     160    31294   175345
  file:       30_000, // 42802     149     2128    14909
  web:        75_000, //   889    7328    17328    36682
  mcp:        85_000, //  9962      33     3401    41562
  code:      320_000, // 19773    1874    31134   157983
  user:         null, //   631  102294  1227898  6871248
  other:      30_000, //  2282      40      964     8718
};

const override = Number(process.env.CW_METRICS_LIMIT_MS);
export function limitFor(category: ToolCategory) {
  return override > 0 && limits[category] !== null ? override : limits[category];
}
