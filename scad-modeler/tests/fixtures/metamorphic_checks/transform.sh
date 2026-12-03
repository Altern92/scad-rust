#!/bin/sh
# Apply a deterministic 3D rigid pose to rendered meshes and their declarations.
set -eu
src=$1 dst=$2 seed=$3 geometry_only=${4:-}
OPENSCAD=${OPENSCAD:-openscad}
case "$seed" in
    1) dx=17; dy=-23; dz=31; rx=31; ry=47; rz=25 ;;
    2) dx=-41; dy=13; dz=7; rx=73; ry=19; rz=70 ;;
    3) dx=29; dy=37; dz=-11; rx=14; ry=121; rz=145 ;;
    *) echo "unknown pose seed: $seed" >&2; exit 2 ;;
esac
cp -R "$src" "$dst"
find "$dst" -type f -name '*.stl' -print | while IFS= read -r mesh; do
    original=${mesh%.stl}.source.stl
    mv "$mesh" "$original"
    printf 'translate([%s,%s,%s]) rotate([%s,%s,%s]) import("%s");\n' "$dx" "$dy" "$dz" "$rx" "$ry" "$rz" "$original" > "$dst/translate.scad"
    "$OPENSCAD" -q --backend=Manifold -o "$mesh" "$dst/translate.scad" >/dev/null 2>&1 || exit 1
done
if [ "$geometry_only" != --geometry-only ]; then
    for data in fasteners.json loads.json; do
        [ -f "$dst/$data" ] || continue
        awk -v dx="$dx" -v dy="$dy" -v dz="$dz" -v rx="$rx" -v ry="$ry" -v rz="$rz" '
            function fmt(v) { return sprintf("%.6g", v) }
            function rotate_values(x,y,z,out, x1,y1,z1,x2,y2,z2) {
                x1=x; y1=y*cos_x-z*sin_x; z1=y*sin_x+z*cos_x;
                x2=x1*cos_y+z1*sin_y; y2=y1; z2=-x1*sin_y+z1*cos_y;
                out[1]=x2*cos_z-y2*sin_z; out[2]=x2*sin_z+y2*cos_z; out[3]=z2;
            }
            function rotate_coords(nums,dx,dy,dz,field, x,y,z,tx,ty,tz) {
                x=nums[1]+0; y=nums[2]+0; z=nums[3]+0;
                rotate_values(x,y,z,rotated);
                tx=0; ty=0; tz=0;
                if (field ~ /"start"|"support"|"at"/) { tx=dx; ty=dy; tz=dz; }
                return fmt(rotated[1]+tx) ", " fmt(rotated[2]+ty) ", " fmt(rotated[3]+tz);
            }
            function shifted(line, dx,dy,dz, pos,begin, field,left,right,nums,prefix,suffix,coords) {
                pos=1
                while (match(substr(line,pos), /"(start|support|at|axis|force_N|print_up)"[[:space:]]*:[[:space:]]*\[[^]]*,[^]]*,[^]]*\]/)) {
                    begin=pos+RSTART-1; field=substr(line,begin,RLENGTH);
                    left=index(field,"["); right=index(field,"]"); split(substr(field,left+1,right-left-1),nums,",");
                    prefix=substr(line,1,begin+left-1); suffix=substr(line,begin+right-1);
                    coords=rotate_coords(nums,dx,dy,dz,field);
                    line=prefix coords suffix; pos=begin+left+length(coords)+1;
                }
                return line;
            }
            BEGIN {
                pi=3.141592653589793
                rx=rx*pi/180; ry=ry*pi/180; rz=rz*pi/180
                sin_x=sin(rx); cos_x=cos(rx); sin_y=sin(ry); cos_y=cos(ry); sin_z=sin(rz); cos_z=cos(rz)
            }
            pending {
                if (match($0, /[-+]?[0-9]+([.][0-9]*)?([eE][-+]?[0-9]+)?/)) {
                    nums[component]=substr($0,RSTART,RLENGTH)+0; lines[component]=$0; component++;
                    if (component==4) {
                        x=nums[1]; y=nums[2]; z=nums[3]; rotate_values(x,y,z,result);
                        tx=0; ty=0; tz=0;
                        if (pending_field=="start" || pending_field=="support" || pending_field=="at") { tx=dx; ty=dy; tz=dz; }
                        result[1]+=tx; result[2]+=ty; result[3]+=tz;
                        for (i=1; i<=3; i++) {
                            line=lines[i]; match(line, /[-+]?[0-9]+([.][0-9]*)?([eE][-+]?[0-9]+)?/);
                            line=substr(line,1,RSTART-1) fmt(result[i]) substr(line,RSTART+RLENGTH);
                            print line;
                        }
                        pending=0; delete nums; delete lines; delete result;
                    }
                    next;
                }
                print; next;
            }
            /"(start|support|at|axis|force_N|print_up)"[[:space:]]*:[[:space:]]*\[[[:space:]]*$/ {
                pending=1; component=1; pending_field=$0; match(pending_field, /"(start|support|at|axis|force_N|print_up)"/); pending_field=substr(pending_field,RSTART+1,RLENGTH-2); print; next
            }
            { print shifted($0, dx,dy,dz); }
        ' "$dst/$data" > "$dst/$data.tmp"
        mv "$dst/$data.tmp" "$dst/$data"
    done
fi
