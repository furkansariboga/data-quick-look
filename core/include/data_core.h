// The Rust core as C functions. Strings are UTF-8 and belong to their owner.
// Functions of one document must not run at the same time, except dql_cancel and dql_order.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct DQLDocument DQLDocument;
typedef enum { DQLDone = 0, DQLFailed = 1, DQLCancelled = 2 } DQLStatus;

enum { DQLNodeTable, DQLNodeView, DQLNodeGroup, DQLNodeDataset, DQLNodeColumns, DQLNodeRowGroups, DQLNodeInformation };

// One entry of the sidebar.
typedef struct {
    const char *name;
    const char *detail;
    const char *structure;  // name of the second table, such as "Columns"; empty when there is none
    uint32_t depth;
    uint8_t kind;
} DQLNode;

typedef struct {
    const char *name;
    const char *detail;  // the type
    bool numeric;
} DQLColumn;

enum { DQLCellText, DQLCellNumber, DQLCellNull, DQLCellBlob, DQLCellBad };

typedef struct {
    const char *text;
    uint8_t kind;
} DQLCell;

typedef struct {
    const DQLColumn *columns;
    size_t columnCount;
    const DQLCell *cells;  // row by row
    size_t rowCount;
    int64_t firstRow;  // number of the first row; -1: rows have no numbers
    const char *summary;
    const char *notice;  // one per line; empty when there is none
} DQLTable;

// Writes a sentence for the user to `error` when it fails.
DQLStatus dql_open(const char *path, double maxSeconds, DQLDocument **document, char *error, size_t errorSize);
void dql_close(DQLDocument *document);
const char *dql_format(const DQLDocument *document);
const DQLNode *dql_nodes(const DQLDocument *document, size_t *count);
size_t dql_first(const DQLDocument *document);  // the entry to show first

DQLStatus dql_table(const DQLDocument *document, size_t node, bool structure, size_t maxRows, size_t maxColumns, double maxSeconds,
                    uint64_t order, const DQLTable **table, char *error, size_t errorSize);
void dql_table_free(const DQLTable *table);
// Ends every dql_table soon whose `order` is from before this call, also one that
// has not started yet. Both can be called from any thread.
void dql_cancel(const DQLDocument *document);
uint64_t dql_order(const DQLDocument *document);

#ifdef __cplusplus
}
#endif
