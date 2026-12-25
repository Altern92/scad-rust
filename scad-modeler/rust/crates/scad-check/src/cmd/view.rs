//! Offline HTML diagnostic viewer for Validation Records.
use crate::output::CliOutput;
use clap::Args;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_GEOMETRY: u64 = 64 * 1024 * 1024;

#[derive(Debug, Args)]
pub(crate) struct View {
    /// Validation result JSON; may be supplied more than once.
    #[arg(long = "result", required = true)]
    results: Vec<PathBuf>,
    /// Output self-contained HTML file.
    #[arg(long, required = true)]
    out: PathBuf,
    /// Root that geometry paths must remain inside.
    #[arg(long)]
    root: Option<PathBuf>,
}

fn safe_json(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".into())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn bounds_valid(location: &Value) -> bool {
    let Some(bounds) = location.get("bbox_mm").and_then(Value::as_array) else {
        return false;
    };
    if bounds.len() != 2 {
        return false;
    }
    let coords: Option<Vec<Vec<f64>>> = bounds
        .iter()
        .map(|side| {
            side.as_array().and_then(|a| {
                (a.len() == 3)
                    .then(|| {
                        a.iter()
                            .map(scad_core::num::produced)
                            .collect::<Option<Vec<_>>>()
                    })
                    .flatten()
            })
        })
        .collect();
    coords.is_some_and(|c| {
        (0..3).all(|axis| {
            c[0][axis].is_finite() && c[1][axis].is_finite() && c[0][axis] <= c[1][axis]
        })
    })
}

fn cli_error(message: impl Into<String>) -> CliOutput {
    CliOutput {
        stderr: format!("ERROR: {}\n", message.into()),
        exit_code: 4,
        ..Default::default()
    }
}

impl View {
    pub(crate) fn run(self) -> CliOutput {
        let mut records = Vec::new();
        let mut meshes: Vec<Mesh> = Vec::new();
        let explicit_root = self.root.as_ref().and_then(|p| fs::canonicalize(p).ok());
        if self.root.is_some() && explicit_root.is_none() {
            return cli_error("--root is not a readable directory");
        }
        for result_path in &self.results {
            let bytes = match fs::read(result_path) {
                Ok(b) => b,
                Err(e) => return cli_error(format!("cannot read {}: {e}", result_path.display())),
            };
            let doc: Value = match serde_json::from_slice(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    return cli_error(format!(
                        "invalid result JSON {}: {e}",
                        result_path.display()
                    ));
                }
            };
            let Some(rows) = doc.get("records").and_then(Value::as_array) else {
                return cli_error(format!("{} has no records array", result_path.display()));
            };
            let base = explicit_root.clone().or_else(|| {
                // `r.json` has an empty parent: that is the current directory, not "no root".
                let parent = result_path.parent().filter(|p| !p.as_os_str().is_empty());
                fs::canonicalize(parent.unwrap_or(Path::new("."))).ok()
            });
            let Some(base) = base else {
                return cli_error(format!(
                    "cannot resolve the directory of {}",
                    result_path.display()
                ));
            };
            for record in rows {
                let mut record = record.clone();
                if record
                    .get("location")
                    .is_some_and(|location| !bounds_valid(location))
                {
                    return cli_error(format!(
                        "invalid location in record {}",
                        record
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("<unknown>")
                    ));
                }
                let mut geometry_status = Vec::new();
                if let Some(inputs) = record
                    .pointer("/derived_from/geometry")
                    .and_then(Value::as_array)
                {
                    for geometry in inputs {
                        let Some(path_text) = geometry.get("path").and_then(Value::as_str) else {
                            geometry_status.push("geometry not loaded: invalid path".to_owned());
                            continue;
                        };
                        let path = Path::new(path_text);
                        let joined = if path.is_absolute() {
                            path.to_path_buf()
                        } else {
                            base.join(path)
                        };
                        let canonical = match fs::canonicalize(&joined) {
                            Ok(p) => p,
                            Err(_) => {
                                geometry_status.push(format!("geometry not loaded: {path_text}"));
                                continue;
                            }
                        };
                        if !canonical.starts_with(&base) {
                            geometry_status
                                .push(format!("geometry not loaded: outside root ({path_text})"));
                            continue;
                        }
                        let metadata = match fs::metadata(&canonical) {
                            Ok(m) => m,
                            Err(_) => {
                                geometry_status.push(format!("geometry not loaded: {path_text}"));
                                continue;
                            }
                        };
                        if metadata.len() > MAX_GEOMETRY {
                            geometry_status
                                .push(format!("geometry not loaded: {path_text} (over 64 MB)"));
                            continue;
                        }
                        let data = match fs::read(&canonical) {
                            Ok(b) => b,
                            Err(_) => {
                                geometry_status.push(format!("geometry not loaded: {path_text}"));
                                continue;
                            }
                        };
                        let expected = geometry
                            .get("sha256")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if expected.is_empty() {
                            geometry_status.push(format!("STALE: missing sha256 ({path_text})"));
                            continue;
                        }
                        let stale = expected != format!("{:x}", Sha256::digest(&data));
                        if stale {
                            geometry_status.push(format!("STALE: {path_text}"));
                        }
                        // A stale in-root mesh is still drawn, so the part can be shown amber (AC-R93.1).
                        match scad_mesh::load(&canonical) {
                            Ok(mesh) => {
                                if !stale {
                                    geometry_status.push(format!("loaded:{path_text}"));
                                }
                                let triangles: Vec<_> = mesh
                                    .faces
                                    .iter()
                                    .map(|face| face.map(|i| mesh.vertices[i as usize]))
                                    .collect();
                                match meshes.iter_mut().find(|m: &&mut Mesh| m.path == path_text) {
                                    Some(m) => m.stale |= stale,
                                    None => meshes.push(Mesh {
                                        path: path_text.to_owned(),
                                        triangles: json!(triangles),
                                        stale,
                                    }),
                                }
                            }
                            Err(_) if !stale => geometry_status
                                .push(format!("geometry not loaded: invalid STL ({path_text})")),
                            Err(_) => {}
                        }
                    }
                }
                record["_viewer_geometry_status"] = json!(geometry_status);
                records.push(record);
            }
        }
        let meshes: Vec<Value> = meshes
            .iter()
            .map(|m| json!({"path": m.path, "triangles": m.triangles, "colour": part_colour(&records, &m.path, m.stale)}))
            .collect();
        let html = format!(
            r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>SCAD diagnostics</title><style>
*{{box-sizing:border-box}}body{{margin:0;background:#111827;color:#e5e7eb;font:14px system-ui;display:grid;grid-template-columns:minmax(0,1fr) 360px;height:100vh}}canvas{{width:100%;height:100%;touch-action:none}}aside{{overflow:auto;padding:16px;background:#1f2937}}h1{{font-size:18px;margin:0 0 12px}}.row{{padding:10px;border-bottom:1px solid #374151;cursor:pointer}}.row:hover{{background:#374151}}.muted{{color:#9ca3af}}@media(max-width:700px){{body{{grid-template-columns:1fr;grid-template-rows:60vh 40vh}}}}
</style></head><body><canvas id="v"></canvas><aside><h1>Validation records</h1><div id="records"></div><p class="muted">Drag to orbit · wheel or pinch to zoom · right drag or two fingers to pan</p></aside><script>
const R={records};const M={meshes};
const esc=s=>String(s??'').replace(/[&<>"']/g,c=>({{'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}}[c]));
const status=r=>r._viewer_geometry_status||[];const stale=r=>status(r).some(x=>x.startsWith('STALE:'));
const partColor={{red:[0.9,.13,.16],amber:[1,.62,.12],grey:[.55,.59,.65]}};
document.getElementById('records').innerHTML=R.map((r,i)=>`<div class="row" data-i="${{i}}"><b>${{esc(stale(r)?'STALE':r.verdict)}} · ${{esc(r.check)}}</b><br>${{esc(r.id)}}<br><span class="muted">${{esc(r.measured?`${{r.measured.value}} ${{r.measured.unit}}`: 'No measured value')}} ${{status(r).filter(x=>!x.startsWith('loaded:')).map(esc).join('; ')}}</span></div>`).join('');
const c=document.querySelector('canvas'),gl=c.getContext('webgl');if(!gl){{document.getElementById('records').insertAdjacentHTML('beforeend','<p>WebGL unavailable</p>')}}else{{
const vs=`attribute vec3 p;attribute vec3 n;uniform mat4 m;uniform float lit;varying float l;void main(){{gl_Position=m*vec4(p,1.);vec3 q=(m*vec4(n,0.)).xyz+vec3(0.,0.,1e-9);l=lit>.5?.35+.65*abs(normalize(q).z):1.;}}`,fs=`precision mediump float;uniform vec3 color;varying float l;void main(){{gl_FragColor=vec4(color*l,1.);}}`;
function shader(t,s){{let x=gl.createShader(t);gl.shaderSource(x,s);gl.compileShader(x);return x}}let pr=gl.createProgram();gl.attachShader(pr,shader(gl.VERTEX_SHADER,vs));gl.attachShader(pr,shader(gl.FRAGMENT_SHADER,fs));gl.linkProgram(pr);gl.useProgram(pr);
let meshes=M.map(x=>({{path:x.path,tri:x.triangles,color:partColor[x.colour]}})),lo=[Infinity,Infinity,Infinity],hi=[-Infinity,-Infinity,-Infinity],focus=[0,0,0],span=1;for(const x of meshes)for(const tri of x.tri)for(const p of tri)for(let a=0;a<3;a++){{lo[a]=Math.min(lo[a],p[a]);hi[a]=Math.max(hi[a],p[a])}}if(Number.isFinite(lo[0])){{focus=lo.map((v,a)=>(v+hi[a])/2);span=Math.max(...hi.map((v,a)=>v-lo[a]),1)}}let rot=[.35,.55],zoom=1,pan=[0,0],drag=null,pointers=new Map();
function buf(a){{let b=gl.createBuffer();gl.bindBuffer(gl.ARRAY_BUFFER,b);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);return b}}function bind(b,name){{let l=gl.getAttribLocation(pr,name);gl.bindBuffer(gl.ARRAY_BUFFER,b);gl.enableVertexAttribArray(l);gl.vertexAttribPointer(l,3,gl.FLOAT,false,0,0)}}for(const x of meshes){{let a=[],n=[];for(const [p,q,r] of x.tri){{let u=q.map((v,i)=>v-p[i]),w=r.map((v,i)=>v-p[i]),f=[u[1]*w[2]-u[2]*w[1],u[2]*w[0]-u[0]*w[2],u[0]*w[1]-u[1]*w[0]];a.push(...p,...q,...r);n.push(...f,...f,...f)}}x.pb=buf(a);x.nb=buf(n);x.count=a.length/3}}
function draw(){{let d=window.devicePixelRatio||1;c.width=c.clientWidth*d;c.height=c.clientHeight*d;gl.viewport(0,0,c.width,c.height);gl.enable(gl.DEPTH_TEST);gl.clearColor(.067,.09,.13,1);gl.clear(gl.COLOR_BUFFER_BIT|gl.DEPTH_BUFFER_BIT);let sx=Math.sin(rot[0]),cx=Math.cos(rot[0]),sy=Math.sin(rot[1]),cy=Math.cos(rot[1]),k=.9*zoom/span,m=gl.getUniformLocation(pr,'m'),tx=pan[0]-(cy*focus[0]-sy*focus[1])*k,ty=pan[1]-(sx*sy*focus[0]+cx*focus[1]+sx*cy*focus[2])*k,tz=-(cx*sy*focus[0]-sx*focus[1]+cx*cy*focus[2])*k;gl.uniformMatrix4fv(m,false,new Float32Array([cy*k,sx*sy*k,cx*sy*k,0,0,cx*k,-sx*k,0,-sy*k,sx*cy*k,cx*cy*k,0,tx,ty,tz,1]));gl.uniform1f(gl.getUniformLocation(pr,'lit'),1);for(const x of meshes){{bind(x.pb,'p');bind(x.nb,'n');gl.uniform3fv(gl.getUniformLocation(pr,'color'),x.color);gl.drawArrays(gl.TRIANGLES,0,x.count)}}gl.uniform1f(gl.getUniformLocation(pr,'lit'),0);gl.disableVertexAttribArray(gl.getAttribLocation(pr,'n'));gl.disable(gl.DEPTH_TEST);for(const r of R)if(r.location?.bbox_mm){{let [[x0,y0,z0],[x1,y1,z1]]=r.location.bbox_mm,v=[[x0,y0,z0],[x1,y0,z0],[x1,y1,z0],[x0,y1,z0],[x0,y0,z1],[x1,y0,z1],[x1,y1,z1],[x0,y1,z1]],e=[0,1,1,2,2,3,3,0,4,5,5,6,6,7,7,4,0,4,1,5,2,6,3,7],a=[];for(let i of e)a.push(...v[i]);let b=gl.createBuffer();gl.bindBuffer(gl.ARRAY_BUFFER,b);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(a),gl.STATIC_DRAW);let loc=gl.getAttribLocation(pr,'p');gl.enableVertexAttribArray(loc);gl.vertexAttribPointer(loc,3,gl.FLOAT,false,0,0);gl.uniform3fv(gl.getUniformLocation(pr,'color'),[1,.12,.12]);gl.drawArrays(gl.LINES,0,a.length/3);gl.deleteBuffer(b)}}requestAnimationFrame(draw)}}
c.onpointerdown=e=>{{pointers.set(e.pointerId,[e.clientX,e.clientY]);drag=[e.clientX,e.clientY,e.button];c.setPointerCapture(e.pointerId)}};c.onpointermove=e=>{{if(pointers.has(e.pointerId)&&pointers.size>1){{let old=[...pointers.values()],dx=e.clientX-old[0][0],dy=e.clientY-old[0][1],dist=Math.hypot(old[0][0]-old[1][0],old[0][1]-old[1][1]);pointers.set(e.pointerId,[e.clientX,e.clientY]);let now=[...pointers.values()],next=Math.hypot(now[0][0]-now[1][0],now[0][1]-now[1][1]);if(dist>0)zoom*=next/dist;pan[0]+=dx/c.clientWidth;pan[1]-=dy/c.clientHeight;return}}if(!drag)return;let dx=e.clientX-drag[0],dy=e.clientY-drag[1];drag[0]=e.clientX;drag[1]=e.clientY;pointers.set(e.pointerId,[e.clientX,e.clientY]);if(drag[2]===2){{pan[0]+=dx/c.clientWidth;pan[1]-=dy/c.clientHeight}}else{{rot[0]+=dx*.008;rot[1]+=dy*.008}}}};c.onpointerup=e=>{{pointers.delete(e.pointerId);drag=null}};c.onpointercancel=e=>{{pointers.delete(e.pointerId);drag=null}};c.oncontextmenu=e=>e.preventDefault();c.onwheel=e=>{{zoom*=e.deltaY>0?.92:1.08;e.preventDefault()}};window.onresize=draw;
document.querySelectorAll('.row').forEach(el=>el.onclick=()=>{{let r=R[+el.dataset.i],loc=r.location,b=loc?.bbox_mm;if(!b){{let names=(r.derived_from?.geometry||[]).map(g=>g.path),x=meshes.find(m=>names.includes(m.path));if(x){{let l=[Infinity,Infinity,Infinity],h=[-Infinity,-Infinity,-Infinity];for(let tri of x.tri)for(let p of tri)for(let a=0;a<3;a++){{l[a]=Math.min(l[a],p[a]);h[a]=Math.max(h[a],p[a])}}b=[l,h]}}}}if(b){{focus=b[0].map((v,a)=>(v+b[1][a])/2);span=Math.max(...b[1].map((v,a)=>v-b[0][a]),1);zoom=1.5;pan=[0,0]}}}});draw();}}
</script></body></html>"#,
            records = safe_json(&json!(records)),
            meshes = safe_json(&json!(meshes))
        );
        if let Err(e) = fs::write(&self.out, html) {
            return cli_error(format!("cannot write {}: {e}", self.out.display()));
        }
        let reasons: Vec<_> = records
            .iter()
            .flat_map(|r| {
                r.get("_viewer_geometry_status")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter_map(Value::as_str)
            .filter(|s| !s.starts_with("loaded:"))
            .map(str::to_owned)
            .collect();
        let exit_code = if reasons.is_empty() { 0 } else { 2 };
        CliOutput {
            stdout: format!("Wrote {}\n", self.out.display()),
            stderr: if reasons.is_empty() {
                String::new()
            } else {
                format!("{}\n", reasons.join("\n"))
            },
            exit_code,
            verdict: if reasons.is_empty() {
                (&scad_core::Verdict::Done).into()
            } else {
                (&scad_core::Verdict::Degraded("viewer geometry has reasons".into())).into()
            },
            ..Default::default()
        }
    }
}

struct Mesh {
    path: String,
    triangles: Value,
    stale: bool,
}

/// Red when a FAIL record uses the part; amber when its mesh is stale or a record on it is undecided (AC-R93.1).
fn part_colour(records: &[Value], path: &str, stale: bool) -> &'static str {
    let on_part = || {
        records.iter().filter(move |r| {
            r.pointer("/derived_from/geometry")
                .and_then(Value::as_array)
                .is_some_and(|g| g.iter().any(|g| g["path"] == path))
        })
    };
    if on_part().any(|r| r["verdict"] == "FAIL") {
        "red"
    } else if stale
        || on_part().any(|r| matches!(r["verdict"].as_str(), Some("INCONCLUSIVE" | "ADVISORY")))
    {
        "amber"
    } else {
        "grey"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "scad-view-{}-{id}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn result_file(root: &Path, geometry_path: &str, hash: &str, id: &str) -> PathBuf {
        let result = root.join("result.json");
        let doc = json!({"records":[{"id":id,"check":"collisions","verdict":"FAIL","derived_from":{"geometry":[{"path":geometry_path,"sha256":hash,"repaired":false}]},"measured":{"value":1.0,"unit":"mm"}}]});
        fs::write(&result, serde_json::to_vec(&doc).unwrap()).unwrap();
        result
    }

    const STL: &str = "solid test\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid test\n";
    #[test]
    fn html_json_escapes_script_breakout() {
        let input = json!("</script><script>alert(1)</script>");
        let encoded = safe_json(&input);
        assert!(!encoded.contains("</script>"));
        assert!(encoded.contains("\\u003c/script"));
    }
    #[test]
    fn location_box_rejects_reversed_and_nonfinite_coordinates() {
        assert!(!bounds_valid(&json!({"bbox_mm":[[1,0,0],[0,1,1]]})));
        assert!(!bounds_valid(&json!({"bbox_mm":[[0,0,0],["NaN",1,1]]})));
        assert!(bounds_valid(&json!({"bbox_mm":[[0,0,0],[1,1,1]]})));
    }

    #[test]
    fn view_writes_one_html_with_record_and_mesh_and_returns_zero() {
        let root = temp_dir();
        fs::write(root.join("part.stl"), STL).unwrap();
        let hash = format!("{:x}", Sha256::digest(STL.as_bytes()));
        let malicious = "</script><script>alert(1)</script>";
        let result = result_file(&root, "part.stl", &hash, malicious);
        let out = root.join("viewer.html");
        let response = View {
            results: vec![result],
            out: out.clone(),
            root: None,
        }
        .run();
        assert_eq!(response.exit_code, 0, "{}", response.stderr);
        let html = fs::read_to_string(out).unwrap();
        assert!(html.contains("\\u003c/script"));
        assert!(!html.contains(malicious));
        assert!(html.contains("part.stl"));
        assert!(html.contains("\"triangles\""));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn view_colours_fail_parts_red_stale_parts_amber_and_others_grey() {
        let root = temp_dir();
        let hash = format!("{:x}", Sha256::digest(STL.as_bytes()));
        for name in ["fail.stl", "stale.stl", "ok.stl"] {
            fs::write(root.join(name), STL).unwrap();
        }
        let record = |id: &str, verdict: &str, path: &str, sha: &str| {
            json!({"id": id, "check": "collisions", "verdict": verdict,
                "derived_from": {"geometry": [{"path": path, "sha256": sha, "repaired": false}]}})
        };
        let doc = json!({"records": [
            record("f", "FAIL", "fail.stl", &hash),
            record("s", "PASS", "stale.stl", &"0".repeat(64)),
            record("o", "PASS", "ok.stl", &hash),
        ]});
        let result = root.join("result.json");
        fs::write(&result, serde_json::to_vec(&doc).unwrap()).unwrap();
        let out = root.join("viewer.html");
        let response = View {
            results: vec![result],
            out: out.clone(),
            root: None,
        }
        .run();
        assert_eq!(response.exit_code, 2, "stale geometry still exits 2");
        let html = fs::read_to_string(&out).unwrap();
        assert_eq!(html.matches("<html").count(), 1);
        assert!(
            !html.contains("src=\"http") && !html.contains("href=\"http"),
            "offline page"
        );
        let meshes = html
            .split("const M=")
            .nth(1)
            .unwrap()
            .split(";\n")
            .next()
            .unwrap();
        let meshes: Vec<Value> = serde_json::from_str(meshes).unwrap();
        let colour = |path: &str| {
            meshes
                .iter()
                .find(|m| m["path"] == path)
                .map(|m| m["colour"].clone())
        };
        assert_eq!(colour("fail.stl"), Some(json!("red")));
        assert_eq!(colour("stale.stl"), Some(json!("amber")));
        assert_eq!(colour("ok.stl"), Some(json!("grey")));
        assert!(html.contains("red:[0.9,.13,.16],amber:[1,.62,.12]"));
        assert!(html.contains("color:partColor[x.colour]"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn view_marks_stale_geometry_and_traversal_without_reading_it() {
        let parent = temp_dir();
        let root = parent.join("root");
        fs::create_dir(&root).unwrap();
        let outside = parent.join("outside.stl");
        fs::write(&outside, STL).unwrap();
        let result = result_file(&root, "../outside.stl", &"0".repeat(64), "stale-id");
        let out = root.join("viewer.html");
        let response = View {
            results: vec![result],
            out: out.clone(),
            root: Some(root.clone()),
        }
        .run();
        assert_eq!(response.exit_code, 2);
        assert!(response.stderr.contains("outside root"));
        assert!(!response.stderr.contains("STALE:"));
        let html = fs::read_to_string(out).unwrap();
        assert!(html.contains("geometry not loaded: outside root"));
        assert!(!html.contains("\"triangles\""));
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn view_marks_changed_stl_stale_and_exits_two() {
        let root = temp_dir();
        fs::write(root.join("part.stl"), STL).unwrap();
        let result = result_file(&root, "part.stl", &"0".repeat(64), "stale-record");
        let out = root.join("viewer.html");
        let response = View {
            results: vec![result],
            out: out.clone(),
            root: None,
        }
        .run();
        assert_eq!(response.exit_code, 2);
        assert!(response.stderr.contains("STALE: part.stl"));
        assert!(fs::read_to_string(out).unwrap().contains("STALE"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn view_returns_usage_code_for_unreadable_or_invalid_result() {
        let root = temp_dir();
        let bad = root.join("bad.json");
        fs::write(&bad, "{").unwrap();
        let response = View {
            results: vec![bad],
            out: root.join("out.html"),
            root: None,
        }
        .run();
        assert_eq!(response.exit_code, 4);
        fs::remove_dir_all(root).unwrap();
    }
}
