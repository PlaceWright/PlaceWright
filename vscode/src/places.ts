// The places a game's `placewright.toml` lists.

export interface Place {
    id: number;
    file: string;
    start: boolean;
}

/**
 * Reads the places that can be chosen between: those with an id and a file. It reads no more
 * of TOML than how these are written, as `placewright-cli` is what understands the file and
 * says what is wrong in it.
 */
export function places(text: string): Place[] {
    const found: Partial<Place>[] = [];
    let inside = false;
    for (const line of text.split(/\r?\n/)) {
        const table = /^\s*\[\[?\s*([^\]]*?)\s*\]/.exec(line);
        if (table) {
            inside = table[1] === "places";
            if (inside) {
                found.push({});
            }
            continue;
        }
        const place = found.at(-1);
        const field = /^\s*(id|file|start)\s*=\s*(?:"([^"]*)"|'([^']*)'|([\w]+))/.exec(line);
        if (!inside || !place || !field) {
            continue;
        }
        const value = field[2] ?? field[3] ?? field[4] ?? "";
        if (field[1] === "id") {
            place.id = Number(value.replaceAll("_", ""));
        } else if (field[1] === "file") {
            place.file = value;
        } else {
            place.start = value === "true";
        }
    }
    return found.flatMap(({ id, file, start }) =>
        id !== undefined && Number.isSafeInteger(id) && file !== undefined ? [{ id, file, start: start === true }] : [],
    );
}
