#!/bin/sh
# Compare numeric checker reports with the original 0.05 mm / 1% tolerance.
set -eu
awk '
    function mask_coords(s) { gsub(/\[[0-9., +\-]+\]/, "[xyz]", s); return s }
    function normalized(s) { s=mask_coords(s); gsub(/[-+]?[0-9]+([.][0-9]*)?([eE][-+]?[0-9]+)?/, "#", s); return s }
    function number(s, idx, matched) {
        s=mask_coords(s)
        for (idx=1; idx<=number_index; idx++) {
            if (!match(s, /[-+]?[0-9]+([.][0-9]*)?([eE][-+]?[0-9]+)?/)) return ""
            matched=substr(s,RSTART,RLENGTH)
            s=substr(s,RSTART+RLENGTH)
        }
        return matched+0
    }
    FNR==NR { first[FNR]=$0; first_count=FNR; next }
    {
        second_count=FNR
        if (FNR>first_count || normalized(first[FNR]) != normalized($0)) { bad=1; next }
        for (number_index=1; ; number_index++) {
            left=number(first[FNR]); right=number($0)
            if (left=="" && right=="") break
            delta=left-right; if (delta<0) delta=-delta
            magnitude=left; if (magnitude<0) magnitude=-magnitude
            limit=0.05; if (0.01*magnitude>limit) limit=0.01*magnitude
            if (left=="" || right=="" || delta>limit) bad=1
        }
    }
    END { if (first_count!=second_count) bad=1; if (bad) exit 1; print "same" }
' "$1" "$2"
