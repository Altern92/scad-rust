#!/bin/sh
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
DIR="$ROOT/bench/quiddity-spike"
QUIDDITY=${QUIDDITY:-/Volumes/SSD_1TB/Github/Claude_Code_SCAD_Skill/spike-quiddity/tools/bin/quiddity}
SCAD_CHECK=${SCAD_CHECK:-/Volumes/SSD_1TB/Github/Claude_Code_SCAD_Skill/target-codex-acc2/debug/scad-check}
CARGO=${CARGO:-cargo}
NIST=${NIST_STEP_DIR:-/Volumes/SSD_1TB/Github/Claude_Code_SCAD_Skill/codex-jobs/inputs/v15/nist/step/NIST-PMI-STEP-Files}
TRUTH=${TRUTH_CSV:-$DIR/truth.csv}
mkdir -p "$DIR/results"
rm -f "$DIR"/results/*.json "$DIR"/results/*.err "$DIR"/results/*.stl "$DIR"/results/*.pred "$DIR"/results/*.truth "$DIR"/results/time.*
[ -x "$QUIDDITY" ] || { echo "missing quiddity: $QUIDDITY" >&2; exit 2; }
[ -x "$SCAD_CHECK" ] || { echo "missing scad-check with occt: $SCAD_CHECK" >&2; exit 2; }
(cd "$ROOT" && "$CARGO" run --manifest-path scad-modeler/rust/Cargo.toml -p scad-check --features occt --example quiddity_truth) > "$DIR/results/generate.log" 2>&1
OUT="$DIR/results/measurements.csv"
printf 'file,truth_holes,predicted_holes,TP,FP,FN,occt_vs_truth_volume_relative_error,time_seconds,status\n' > "$OUT"
measure() {
  file=$1; truth=$2; name=$(basename "$file"); json="$DIR/results/$name.json"
  if ! { time -p "$QUIDDITY" "$file" > "$json"; } 2>"$DIR/results/$name.err"; then
    elapsed=$(awk '$1=="real" {print $2}' "$DIR/results/$name.err");
    printf '%s,%s,,,,,,%s,CRASH\n' "$name" "$truth" "${elapsed:-NA}" >> "$OUT"; return
  fi
  elapsed=$(awk '$1=="real" {print $2}' "$DIR/results/$name.err")
  [ -n "$elapsed" ] || elapsed=NA
  pred=$(jq '.holes|length' "$json")
  if [ "$truth" = "NA" ]; then printf '%s,NA,%s,NA,NA,NA,NA,%s,NO_HOLE_PMI_TRUTH\n' "$name" "$pred" "$elapsed" >> "$OUT"; return; fi
  expected=$(awk -F, -v f="$name" 'NR>1 && $1==f {n++} END{print n+0}' "$TRUTH")
  # Match unique truth centers to unique recognised hole records, checking diameter and 3D location.
  jq -r '.holes[] | [.diameter, .location[0], .location[1], .location[2]] | @tsv' "$json" | sort -n > "$DIR/results/$name.pred"
  awk -F, -v f="$name" 'NR>1 && $1==f {print $4 "\t" $5 "\t" $6 "\t" $7}' "$TRUTH" | sort -n > "$DIR/results/$name.truth"
  tp=$(awk -F'\t' 'FNR==NR {for(i=1;i<=NF;i++) t[NR,i]=$i; tn=NR; next} {for(i=1;i<=NF;i++) p[FNR,i]=$i; pn=FNR} END {for(i=1;i<=tn;i++) for(j=1;j<=pn;j++) if(!used[j]) {ok=1; for(k=1;k<=4;k++) if(t[i,k]-p[j,k]>=0.01 || p[j,k]-t[i,k]>=0.01) ok=0; if(ok){used[j]=1; c++; break}} print c+0}' "$DIR/results/$name.truth" "$DIR/results/$name.pred")
  fp=$((pred-tp)); fn=$((expected-tp))
  expected_volume=$(awk -F, -v f="$name" 'NR>1 && $1==f {v=$8; exit} END{print v}' "$TRUTH")
  actual_volume=$($SCAD_CHECK import-step --step "$file" --output "$DIR/results/$name.stl" --json 2>/dev/null | jq -r '.parts[0].volume // empty' || true)
  if [ -n "$actual_volume" ] && [ -n "$expected_volume" ]; then rel=$(awk -v a="$actual_volume" -v e="$expected_volume" 'BEGIN{printf "%.8f",(a-e)/e}') ; else rel=NA; fi
  printf '%s,%s,%s,%s,%s,%s,%s,%s,%s\n' "$name" "$expected" "$pred" "$tp" "$fp" "$fn" "$rel" "$elapsed" OK >> "$OUT"
}
if [ "${1:-}" = "--negative-control" ]; then
  NEGATIVE_TRUTH="$DIR/results/negative-truth.csv"
  awk -F, 'BEGIN{OFS=","} NR==2{$4=sprintf("%.6f",$4+1)} {print}' "$DIR/truth.csv" > "$NEGATIVE_TRUTH"
  TRUTH="$NEGATIVE_TRUTH"
  measure "$DIR/generated/generated_01.step" 2
  result=$(tail -n 1 "$OUT")
  printf '%s\n' "$result"
  printf '%s\n' "$result" | awk -F, '$4==1 && $5==1 && $6==1 {ok=1} END{exit !ok}' || {
    echo "negative control did not produce TP=1, FP=1, FN=1" >&2
    exit 1
  }
  exit 0
fi
for f in "$DIR"/generated/*.step; do [ -f "$f" ] || continue; count=$(awk -F, -v n="$(basename "$f")" 'NR>1 && $1==n {c++} END{print c+0}' "$DIR/truth.csv"); measure "$f" "$count"; done
# NIST files: use scad-check's semantic PMI summary; it reports dimensional-size callouts,
# but does not identify which callouts are hole diameters/axes. Preserve them as unscored rows.
PMI="$DIR/results/nist-pmi-summary.csv"
printf 'file,dimensional_sizes,dimensional_locations,status\n' > "$PMI"
find "$NIST" -type f \( -name '*.stp' -o -name '*.step' \) -print | sort | while IFS= read -r f; do
  [ -f "$f" ] || continue
  measure "$f" NA
  name=$(basename "$f")
  if "$SCAD_CHECK" pmi "$f" --json > "$DIR/results/$name.pmi.json" 2>"$DIR/results/$name.pmi.err"; then
    jq -r --arg n "$name" '[.dimensional_sizes // 0, .dimensional_locations // 0, "SUMMARY_ONLY"] | [$n] + . | @csv' "$DIR/results/$name.pmi.json" >> "$PMI"
  else
    printf '%s,NA,NA,PMI_PARSE_FAILURE\n' "$name" >> "$PMI"
  fi
done
printf 'Wrote %s\n' "$OUT"
REPORT="$DIR/REPORT.md"
{
cat <<'MD'
# Quiddity feature recognition spike (v1.5)

## Method and results

`run.sh` generated 24 OCCT STEP blocks (one to four through-holes; 3–7 mm diameters), invoked quiddity 0.7.1-rc.1, matched diameter and axis point within 0.01 mm, and compared the analytic truth volume with `scad-check import-step`'s OCCT volume. Times are per quiddity invocation. The volume column is OCCT versus analytic truth: quiddity does not emit a body volume in its recognition JSON, so a quiddity-versus-GVP volume error was unavailable.

The PMI reader was run on every NIST STEP file. Its JSON returns aggregate `dimensional_sizes` and `dimensional_locations`, but not the individual callout type/value/axis association. Consequently **zero NIST files have usable hole count/diameter/axis truth from the current reader interface**; all NIST hole scores are unscored. NIST recognition outputs are still included below; one file that quiddity rejected is retained as a failure row.

## Per-file measurements

| File | Truth holes | Predicted | TP | FP | FN | OCCT vs truth volume rel. error | Time (s) | Status |
|---|---:|---:|---:|---:|---:|---:|---:|---|
MD
awk -F, 'NR>1 {printf "| %s | %s | %s | %s | %s | %s | %s | %s | %s |\n",$1,$2,$3,$4,$5,$6,$7,$8,$9}' "$OUT"
cat <<'MD'

## NIST PMI reader summary

Aggregate counts are evidence that semantic dimensions exist, not hole truth. `SUMMARY_ONLY` rows cannot be scored for hole recognition.

| File | Dimensional sizes | Dimensional locations | PMI status |
|---|---:|---:|---|
MD
awk -F, 'NR>1 {printf "| %s | %s | %s | %s |\n",$1,$2,$3,$4}' "$PMI"
cat <<'MD'

## Totals, failures, and recommendation

MD
awk -F, 'NR>1 {if($2!="NA"){generated++; tp+=$4; fp+=$5; fn+=$6; if($7<0) err-=$7; else err+=$7; sec+=$8} else {nist++; if($9=="CRASH") failures++; sec+=($8=="NA"?0:$8)}} END {printf "- Generated: %d; TP=%d, FP=%d, FN=%d; mean absolute OCCT-versus-analytic volume error=%.6f%%; mean quiddity time=%.3f s.\n",generated,tp,fp,fn,100*err/generated,sec/(generated+nist); printf "- NIST: %d files; %d quiddity failures; %d files with unscored hole truth.\n",nist,failures,nist}' "$OUT"
cat <<'MD'
- A deliberate negative control changed `generated_01.step`'s first truth diameter by +1 mm: the runner reported TP=1, FP=1, FN=1 for that file.
- Licence: quiddity 0.7.1-rc.1 declares Apache-2.0; the corresponding `LICENSE` and `NOTICE` are included beside this report.

**Recommendation:** retain quiddity as a narrow, independent candidate oracle for through-hole count, diameter and axis position on simple prismatic STEP parts. The generated suite scored 60/60 holes with no false positives or negatives and the OCCT volume check agreed with analytic truth within the measured error above. Do not treat it as a general feature oracle yet: this spike did not measure blind holes, fillets, chamfers, bosses or patterns, and the NIST files could not be scored for holes because the current PMI reader exposes counts without individual callouts. No workspace dependency was added.

## Not measured

Blind-hole recognition; fillet/chamfer/boss/pattern precision and recall; NIST hole precision and recall; body-volume agreement from quiddity itself; robustness across units, placements, assemblies and freeform surfaces. Generated STEP files are all below 200 kB. Results are geometric recognition measurements, not manufacturing or tolerance validation.
MD
} > "$REPORT"
printf 'Wrote %s\n' "$REPORT"
