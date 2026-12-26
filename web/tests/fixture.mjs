export function sample(count = 4) {
  const report = {
    version: 1, headers: ["订单号", "明细编号", "商品名称", "城市", "数量", "单价", "状态"],
    keys: ["订单号", "明细编号"], scope: null, rows: [], total: count, truncated: false,
    summary: { left_rows: 500_000, right_rows: 500_000, added: 0, removed: 0, changed: 0, conflicts: 0, unchanged: 500_000 },
  };
  const names = ["白瓷手冲壶", "山茶色杯套", "胡桃木托盘", "旅行收纳袋", "黄铜书签", "扇形滤纸", "折叠阅读灯"];
  for (let i = 0; i < count; i++) {
    const kind = ["Changed", "Added", "Removed", "Conflict"][i % 4];
    const left = { record: i + 2, values: ["SO-" + (240108 + i), "01", names[i % names.length], "杭州", "2", "168.00", "已付款"] };
    const right = { record: i + 4, values: [...left.values] };
    const change = {
      kind, left, right, changed: [], issue: "",
    };
    if (kind === "Changed") {
      change.changed.push(4, 5, 6);
      right.values.splice(4, 3, "3", "158.00", "已发货");
      report.summary.changed++;
    } else if (kind === "Added") {
      change.left = null;
      report.summary.added++;
    } else if (kind === "Removed") {
      change.right = null;
      report.summary.removed++;
    } else {
      change.right = null;
      change.issue = "字段数不符，预期 7 列，实际 8 列";
      left.values.push("附加值");
      report.summary.conflicts++;
    }
    report.rows.push(change);
  }
  const s = report.summary;
  s.unchanged -= s.changed + s.removed + s.conflicts;
  s.right_rows = s.unchanged + s.added + s.changed;
  return report;
}

// Two 50-column exports, each with two local-only fields removed. The
// selected compound key intentionally differs from the source column order.
export function scoped(count = 1, width = 48) {
  const report = sample(count);
  const aliases = new Map([["订单号", "订单编号"], ["单价", "结算单价"]]);
  while (report.headers.length < width) report.headers.push("商品属性" + (report.headers.length + 1));
  for (const row of report.rows) {
    for (const side of [row.left, row.right]) {
      if (side) while (side.values.length < width) side.values.push("");
    }
  }
  report.keys.reverse();
  report.column_scope = {
    pairs: report.headers.map(left => ({ left, right: aliases.get(left) ?? left })),
    keys: [...report.keys], ignored_left: ["审核人", "创建时间"], ignored_right: ["修改人", "更新时间"],
  };
  return report;
}
