# Weston runs the kiosk shell without a desktop helper client. Follow the
# xdg_toplevel back to its wl_surface so cursor and popup buffers cannot pass.
function object(kind) {
    if (match($0, kind "[@#][0-9]+")) return substr($0, RSTART, RLENGTH)
    return ""
}
/\.get_xdg_surface\(/ { surfaces[object("xdg_surface")] = object("wl_surface") }
/\.get_toplevel\(/ { windows[object("xdg_toplevel")] = surfaces[object("xdg_surface")] }
/\.set_app_id\("io\.github\.Retengart\.DwarfsStudio"\)/ {
    studio = windows[object("xdg_toplevel")]
    attached = 0
}
studio && object("wl_surface") == studio {
    if (/\.attach\(/) attached = /\.attach\(wl_buffer[@#][0-9]+,/
    if (attached && /\.commit\(/) shown = 1
}
END { exit !shown }
