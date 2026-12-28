const $ = selector => document.querySelector(selector);
const world = $("#world"), ground = $("#ground"), drawer = $("#drawer");
const esc = value => String(value).replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"})[c]);
const files = paths => paths.map(path => `<code>${esc(path)}</code>`).join("");
const running = phase => ["approved", "running", "checking"].includes(phase);
const badge = phase => `<span class="badge ${["interrupted","failed"].includes(phase) ? "bad" : ""}">${esc(phase)}</span>`;
const command = checks => checks.checks.map(c => [c.program,...c.args].join(" ")).join("\n");
const artwork = ["acan-core", "acan-git", "acan-server", "acan-hook", "acan-droid", "acan-intent", "acan-witness", "adapter"];
const stages = [["dispatch","Approved"], ["fab","Droid"], ["proving","Checks"], ["land","Landed"]];
const picks = new Set(), checked = new Set(), cameras = {};
let token, map, intent = "", view = "repo", review, order, page, request = 0, timer, busy = false;

function message(text = "") {
  $("#error").textContent = text;
  $("#error").hidden = !text;
}
async function api(path = "", body) {
  const res = await fetch(`/api/factory${path}`, {
    method: body ? "POST" : "GET",
    headers: {Authorization:`Bearer ${token}`, "Content-Type":"application/json"},
    body: body && JSON.stringify(body), cache:"no-store", redirect:"error"
  });
  const data = await res.json().catch(() => null);
  if (!res.ok || data === null) throw Error(data?.what || data?.why || data?.error || `Factory request failed (${res.status})`);
  return data;
}

function applyCamera() {
  const {x,y,k} = cameras[view];
  world.style.transform = `translate(${x}px,${y}px) scale(${k}) translate(-50%,-50%)`;
}
function fit() {
  cameras[view] = {x:0, y:0, k:Math.min(1.25,(ground.clientWidth - 30)/world.offsetWidth,
    (ground.clientHeight - 26)/world.offsetHeight)};
  applyCamera();
}
function zoom(factor, event) {
  const camera = cameras[view];
  const k = Math.max(.1, Math.min(3, camera.k * factor));
  const rect = ground.getBoundingClientRect();
  const dx = event ? event.clientX - rect.left - rect.width/2 : 0;
  const dy = event ? event.clientY - rect.top - rect.height/2 : 0;
  camera.x = dx + (camera.x - dx)*k/camera.k;
  camera.y = dy + (camera.y - dy)*k/camera.k;
  camera.k = k;
  applyCamera();
}
ground.onwheel = e => { e.preventDefault(); zoom(Math.exp(-e.deltaY * .0015), e); };
ground.onpointerdown = e => {
  if (e.target.closest("button")) return;
  ground.setPointerCapture(e.pointerId);
  const {x,y} = cameras[view];
  ground.onpointermove = move => {
    cameras[view].x = x + move.clientX - e.clientX;
    cameras[view].y = y + move.clientY - e.clientY;
    applyCamera();
  };
};
ground.onlostpointercapture = () => { ground.onpointermove = null; };
$("#plus").onclick = () => zoom(1.2);
$("#minus").onclick = () => zoom(1/1.2);
$("#fit").onclick = fit;
window.onresize = () => { if (map) fit(); };

function scene(next = view) {
  view = next;
  const repo = view === "repo";
  $("#repo").setAttribute("aria-pressed", repo);
  $("#factory").setAttribute("aria-pressed", !repo);
  const selection = order?.approval.selection;
  const selected = new Set(selection?.crates ?? picks);
  $("#branch").textContent = `${selection?.branch ?? map.branch} · ${(selection?.base ?? map.base).slice(0,8)}`;
  if (repo) {
    const crates = Object.entries(map.crates);
    $("#label").textContent = "Repo Map";
    $("#status").textContent = `${selected.size} of ${crates.length} crates picked · ${selection?.paths.length ?? checked.size} files ${order ? "approved" : "selected"}`;
    world.style.gridTemplateColumns = `repeat(${Math.min(4, Math.max(1, Math.ceil(Math.sqrt(crates.length * 1.5))))}, 1fr)`;
    world.innerHTML = crates.map(([id, paths], i) => {
      const name = id.split("/").at(-1);
      const art = artwork.includes(name) ? name : artwork[i % artwork.length];
      return `<button class="crate" title="${esc(id)}" data-crate="${esc(id)}" aria-pressed="${selected.has(id)}" ${order || busy ? "disabled" : ""}>
        <img src="${art}.svg" alt=""><b>${esc(name === "." ? "Root crate" : name)}</b>
        <small>${selected.has(id) ? "Picked · " : ""}${paths.length} source file${paths.length === 1 ? "" : "s"}</small></button>`;
    }).join("") || "<p>No tracked Cargo src/*.rs files at this revision.</p>";
  } else {
    $("#label").textContent = "Factory";
    $("#status").textContent = order ? `Order ${order.id} / ${order.card ? "Needs you" : order.phase}` : "Select an order to follow its run";
    const stage = ["approved","running","checking","landed"].indexOf(order?.phase);
    world.style.gridTemplateColumns = "repeat(4,1fr)";
    world.innerHTML = stages.map(([kind,label], i) =>
      `<div class="stage ${i < stage ? "past" : i === stage ? "current" : ""} ${running(order?.phase) ? "live" : ""}">
        <small>0${i+1}</small><img src="${kind}.svg" alt=""><b>${label}</b></div>`).join("");
  }
  if (!cameras[view]) fit(); else applyCamera();
}

function draft() {
  page = "draft";
  order = null;
  review = null;
  scene("repo");
  const paths = [...picks].flatMap(id => map.crates[id]);
  drawer.innerHTML = `<small class="eyebrow">01 / Scope</small>
    <h2>New order</h2><p>Pick crates on the map, then choose the exact files Droid can change.</p>
    <form id="draft">
      <label>Intent<input type="text" maxlength="1500" placeholder="What should change?" required value="${esc(intent)}"></label>
      <div class="row"><b>Files · ${paths.length}</b>${paths.length ? `<button type="button" id="clear">Uncheck all</button>` : ""}</div>
      <div class="files">${paths.map(path => `<label class="file"><input type="checkbox" value="${esc(path)}" ${checked.has(path)?"checked":""}><code>${esc(path)}</code></label>`).join("")}</div>
      <button class="primary" id="review">Review scope</button>
    </form>
    <small class="push">Local branch · ${esc(map.branch)}<br>No remote push</small>`;
  const update = () => { $("#review").disabled = !intent.trim() || !checked.size; };
  $("#draft input").oninput = e => { intent = e.target.value; update(); };
  $("#draft").onchange = e => {
    if (e.target.type !== "checkbox") return;
    checked[e.target.checked ? "add" : "delete"](e.target.value);
    update(); scene();
  };
  if ($("#clear")) $("#clear").onclick = () => { checked.clear(); draft(); };
  $("#draft").onsubmit = e => {
    e.preventDefault();
    if (!checked.size || !intent.trim()) return;
    review = {intent, crates:[...picks], paths:[...checked], branch:map.branch, base:map.base, check_hash:map.checks.sha256};
    page = "review";
    drawer.innerHTML = `<small class="eyebrow">02 / Approval</small><h2>Review scope</h2>
      <b>${esc(intent)}</b><div class="box stack tight"><small>Allow edits only to</small>${files(review.paths)}</div>
      <div class="stack tight"><small>Frozen check · ${map.checks.policy.timeout.secs}s</small>
      <code>${esc(command(map.checks))}</code><small>Digest ${review.check_hash.slice(0,16)}</small></div>
      <p>Starts a paid Droid turn. A pass installs the tested commit on local <b>${esc(review.branch)}</b> at <code>${review.base.slice(0,8)}</code>.</p>
      <button class="primary" id="approve">Approve &amp; dispatch</button>
      <button id="edit">Edit scope</button>`;
    $("#edit").onclick = draft;
    $("#approve").onclick = () => action(async () => {
      const result = await api("/orders", review);
      picks.clear(); checked.clear(); intent = ""; review = null;
      await follow(result.id);
    });
  };
  update();
}

world.onclick = e => {
  const button = e.target.closest("[data-crate]");
  if (!button || order || busy) return;
  const id = button.dataset.crate;
  const op = picks.has(id) ? "delete" : "add";
  picks[op](id);
  map.crates[id].forEach(file => checked[op](file));
  draft();
};

function inspect() {
  const {id, phase, approval:{selection}, error, card, receipt} = order;
  scene();
  drawer.innerHTML = `<div class="row"><small class="eyebrow">Order ${id}</small>${badge(card ? "needs you" : phase)}</div>
    <h2>${esc(selection.intent)}</h2>
    <div class="stack tight box"><small>Crates picked</small>${files(selection.crates)}
    <small>Approved files</small>${files(selection.paths)}</div>
    ${error ? `<p class="box bad">${esc(error)}</p>` : ""}
    ${card ? `<div class="stack tight"><h3>${esc(card.title)}</h3><p>${esc(card.summary)}</p>
      ${card.evidence.map(item => `<pre>${esc(item.code ?? JSON.stringify(item))}</pre>`).join("")}
      ${card.options.map((o,i) => `<button class="box" data-option="${i}">${esc(o.label)}</button>`).join("")}
      <button id="decline">Cancel request</button></div>` : ""}
    ${receipt ? `<button class="primary" id="open">Open receipt</button>` : ""}
    <small class="push">${esc(command(order.approval.checks))}</small>`;
  if (card) {
    const decide = decision => action(async () => {
      await api(`/cards/${encodeURIComponent(card.id)}`,decision);
      await follow(id);
    });
    drawer.querySelectorAll("[data-option]").forEach(button => {
      button.onclick = () => decide({kind:"select_option", option_id:card.options[button.dataset.option].id});
    });
    $("#decline").onclick = () => decide({kind:"cancel"});
  }
  if (receipt) $("#open").onclick = () => action(async () => showReceipt(await api(`/orders/${id}`)));
}

function showReceipt({id, approval, session_id, receipt:{audit, landed_commit}}) {
  const dialog = $("#receipt");
  dialog.innerHTML = `<div class="stack"><div class="row"><small class="eyebrow">Order ${id} / V1 landing receipt</small>
    <button id="close">Close</button></div><div class="row"><h2>${esc(approval.selection.intent)}</h2>${badge(landed_commit ? "landed" : "failed")}</div>
    <div class="box stack tight"><small>Approved paths</small>${files(approval.selection.paths)}
    <small>Changed in the tested commit</small>${files(audit.staged.changed.map(f => f.path))}</div>
    <div class="stack tight"><small>Frozen check</small><code>${esc(command(approval.checks))}</code>
    ${audit.checks.map(check => `<details><summary>${esc(check.id)} · ${esc(typeof check.status === "string" ? check.status : "failed")} · output</summary>
      <pre>${esc(check.stdout + check.stderr)}${check.truncated ? "\n[truncated]" : ""}</pre></details>`).join("")}</div>
    <div class="stack tight"><small>Installed on ${esc(approval.selection.branch)}</small><code>${esc(landed_commit ?? "Not installed")}</code>
    <small>Approved base</small><code>${esc(audit.staged.base)}</code>
    <small>Droid session</small><code>${esc(session_id)}</code>
    <small>Check SHA-256</small><code>${esc(audit.check_hash)}</code></div></div>`;
  $("#close").onclick = () => dialog.close();
  dialog.showModal();
}

async function follow(id) {
  clearTimeout(timer);
  page = "order";
  const version = ++request;
  view = "factory";
  let previous;
  async function refresh() {
    try {
      const next = await api(`/orders/${id}`);
      if (version !== request) return;
      const key = `${next.phase}:${next.card?.id}`;
      if (key !== previous) {
        order = next;
        inspect();
        previous = key;
      }
      message();
      if (!running(next.phase)) return;
    } catch (err) {
      if (version !== request) return;
      message(`Order update failed: ${err.message}. Retrying…`);
    }
    timer = setTimeout(refresh, 400);
  }
  await refresh();
}

async function history() {
  ++request;
  clearTimeout(timer);
  const all = await api("/orders");
  page = "orders";
  order = null;
  scene("factory");
  drawer.innerHTML = `<h2>Orders</h2><small>Latest 50 · this project</small>` +
    (all.map(o => `<button class="history" data-id="${o.id}"><span>#${o.id} ${badge(o.phase)}</span>${esc(o.intent)}</button>`).join("") || "<p>No orders yet.</p>");
  drawer.querySelectorAll("[data-id]").forEach(b => { b.onclick = () => action(() => follow(b.dataset.id)); });
}

async function action(task) {
  if (busy) return;
  busy = true;
  message();
  try { await task(); }
  catch (err) { message(err.message); }
  finally { busy = false; if (map) scene(); }
}
$("#login").onsubmit = e => {
  e.preventDefault();
  action(async () => {
    token = $("#login input").value.trim();
    map = await api();
    $("#login").reset();
    $("#login").hidden = true;
    $("#workspace").hidden = false;
    const recent = await api("/orders");
    if (recent.length && running(recent[0].phase)) await follow(recent[0].id);
    else draft();
  });
};
$("#new").onclick = () => map && action(async () => {
  const fresh = await api();
  ++request; clearTimeout(timer);
  map = fresh; intent = ""; picks.clear(); checked.clear();
  delete cameras.repo;
  draft();
});
$("#orders").onclick = () => map && action(history);
$("#repo").onclick = () => { if (map && !busy) scene("repo"); };
$("#factory").onclick = () => { if (map && !busy) scene("factory"); };
$("#theme").onclick = () => document.documentElement.classList.toggle("dark");
document.addEventListener("keydown", e => {
  if (!map || busy || $("#receipt").open || e.target.matches("input") || e.metaKey || e.ctrlKey || e.altKey) return;
  if (e.key === "Escape" && page === "review") draft();
  if (e.key === "0") fit();
  if (e.key === "m") scene("repo");
  if (e.key === "f") scene("factory");
});
