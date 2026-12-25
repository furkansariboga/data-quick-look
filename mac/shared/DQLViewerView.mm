#import "DQLViewerView.h"

#import "DQLFile.h"

static const NSInteger kMaxRows = 1000;
static const NSInteger kMaxColumns = 200;
static const CGFloat kSidebarWidth = 210;
static const CGFloat kMargin = 12;

// Controls that react to the first click, although Quick Look isn't active.
// Space, Escape and the arrow keys belong to Quick Look, so none takes the keyboard.
@interface DQLOutlineView : NSOutlineView
@end
@implementation DQLOutlineView
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
@end
@interface DQLGridView : NSTableView
@end
@implementation DQLGridView
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
@end
@interface DQLSegments : NSSegmentedControl
@end
@implementation DQLSegments
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
@end

// The table view would set its own height, which has room for one line only.
@interface DQLHeaderView : NSTableHeaderView
@property(nonatomic) CGFloat height;
@end
@implementation DQLHeaderView
- (void)setFrameSize:(NSSize)size { [super setFrameSize:NSMakeSize(size.width, self.height ?: size.height)]; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
@end

// The name of a column, and its type below.
@interface DQLHeaderCell : NSTableHeaderCell
@property(nonatomic, copy) NSString *detail;
@end
@implementation DQLHeaderCell
- (id)copyWithZone:(NSZone *)zone {
    DQLHeaderCell *copy = [super copyWithZone:zone];
    copy->_detail = [_detail copy];
    return copy;
}
- (void)drawInteriorWithFrame:(NSRect)frame inView:(NSView *)view {
    NSMutableParagraphStyle *style = [[NSMutableParagraphStyle alloc] init];
    style.alignment = self.alignment;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    NSRect line = NSInsetRect(frame, 6, 0);
    BOOL two = self.detail.length > 0;
    if (self.stringValue.length == 0) return;  // the space after the last column
    line.size.height = 15;
    line.origin.y = NSMidY(frame) - (two ? 14 : 8);
    [self.stringValue drawInRect:line withAttributes:@{
        NSFontAttributeName : [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold],
        NSForegroundColorAttributeName : NSColor.labelColor,
        NSParagraphStyleAttributeName : style
    }];
    if (!two) return;
    line.origin.y += 14;
    [self.detail drawInRect:line withAttributes:@{
        NSFontAttributeName : [NSFont systemFontOfSize:9],
        NSForegroundColorAttributeName : NSColor.secondaryLabelColor,
        NSParagraphStyleAttributeName : style
    }];
}
@end

@interface DQLSplitView : NSSplitView
@end
@implementation DQLSplitView
- (void)drawDividerInRect:(NSRect)rect {
    if (!self.subviews.firstObject.hidden) [super drawDividerInRect:rect];
}
@end

@interface DQLItem : NSObject
@property(nonatomic) NSInteger node;
@property(nonatomic, copy) NSString *name, *detail, *structure;
@property(nonatomic) uint8_t kind;
@property(nonatomic) NSMutableArray<DQLItem *> *children;
@end
@implementation DQLItem
@end

static NSTextField *makeLabel(CGFloat size, NSFontWeight weight, NSColor *color) {
    NSTextField *label = [NSTextField labelWithString:@""];
    label.font = [NSFont systemFontOfSize:size weight:weight];
    label.textColor = color;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    [label setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    return label;
}

@interface DQLViewerView () <NSOutlineViewDataSource, NSOutlineViewDelegate, NSTableViewDataSource, NSTableViewDelegate, NSSplitViewDelegate>
@end

@implementation DQLViewerView {
    NSSplitView *_split;
    NSScrollView *_sidebarScroll, *_gridScroll;
    NSView *_content, *_noticeBox;
    NSTextField *_title, *_summaryLabel, *_noticeLabel, *_messageLabel;
    NSProgressIndicator *_spinner;
    NSFont *_font, *_nullFont;

    dispatch_queue_t _queue;
    DQLFile *_file;    // only for the main thread to cancel; read on _queue
    NSArray<DQLItem *> *_items;
    DQLItem *_shown;
    DQLSheet *_sheet;
    NSUInteger _generation;  // of the newest load, to drop older results
    NSURL *_url;
    void (^_completion)(NSError *);  // of the load that runs or was stopped
    BOOL _filling, _stopped;
}

- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    _queue = dispatch_queue_create("io.github.furkansariboga.DataQuickLook.reader", DISPATCH_QUEUE_SERIAL);
    _font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    _nullFont = [NSFont systemFontOfSize:10];

    _sidebar = [[DQLOutlineView alloc] init];
    NSTableColumn *names = [[NSTableColumn alloc] initWithIdentifier:@"name"];
    names.resizingMask = NSTableColumnAutoresizingMask;
    [_sidebar addTableColumn:names];
    _sidebar.outlineTableColumn = names;
    _sidebar.headerView = nil;
    _sidebar.rowHeight = 22;
    _sidebar.indentationPerLevel = 12;
    _sidebar.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;
    _sidebar.backgroundColor = NSColor.clearColor;
    _sidebar.allowsEmptySelection = NO;
    _sidebar.focusRingType = NSFocusRingTypeNone;
    _sidebar.dataSource = self;
    _sidebar.delegate = self;
    _sidebar.accessibilityLabel = @"Tables";
    _sidebarScroll = [self scrollViewFor:_sidebar];
    _sidebarScroll.drawsBackground = NO;
    _sidebarScroll.hasHorizontalScroller = NO;

    _grid = [[DQLGridView alloc] init];
    _grid.headerView = [[DQLHeaderView alloc] initWithFrame:NSMakeRect(0, 0, 100, 24)];
    _grid.rowHeight = 19;
    _grid.usesAlternatingRowBackgroundColors = YES;
    _grid.gridStyleMask = NSTableViewSolidVerticalGridLineMask;
    _grid.columnAutoresizingStyle = NSTableViewNoColumnAutoresizing;
    _grid.allowsColumnReordering = NO;
    _grid.focusRingType = NSFocusRingTypeNone;
    _grid.intercellSpacing = NSMakeSize(1, 0);
    if (@available(macOS 11, *)) _grid.style = NSTableViewStylePlain;
    _grid.dataSource = self;
    _grid.delegate = self;
    _gridScroll = [self scrollViewFor:_grid];

    _title = makeLabel(15, NSFontWeightSemibold, NSColor.labelColor);
    _summaryLabel = makeLabel(11, NSFontWeightRegular, NSColor.secondaryLabelColor);
    _summaryLabel.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightRegular];
    _views = [DQLSegments segmentedControlWithLabels:@[ @"Data", @"Columns" ] trackingMode:NSSegmentSwitchTrackingSelectOne
                                              target:self action:@selector(switchView:)];
    _views.controlSize = NSControlSizeSmall;
    _views.font = [NSFont systemFontOfSize:NSFont.smallSystemFontSize];
    _views.hidden = YES;
    _noticeLabel = makeLabel(11, NSFontWeightRegular, NSColor.labelColor);
    _noticeLabel.lineBreakMode = NSLineBreakByWordWrapping;
    _noticeLabel.usesSingleLineMode = NO;
    _noticeLabel.maximumNumberOfLines = 6;
    NSBox *box = [[NSBox alloc] init];
    box.boxType = NSBoxCustom;
    box.borderWidth = 0;
    box.cornerRadius = 5;
    box.fillColor = [NSColor.systemYellowColor colorWithAlphaComponent:.18];
    box.contentViewMargins = NSZeroSize;
    [box.contentView addSubview:_noticeLabel];
    _noticeBox = box;
    _messageLabel = makeLabel(13, NSFontWeightRegular, NSColor.secondaryLabelColor);
    _messageLabel.alignment = NSTextAlignmentCenter;
    _messageLabel.lineBreakMode = NSLineBreakByWordWrapping;
    _messageLabel.usesSingleLineMode = NO;
    _messageLabel.maximumNumberOfLines = 0;
    _spinner = [[NSProgressIndicator alloc] init];
    _spinner.style = NSProgressIndicatorStyleSpinning;
    _spinner.displayedWhenStopped = NO;

    _content = [[NSView alloc] init];
    for (NSView *v in @[ _gridScroll, _title, _summaryLabel, _views, _noticeBox, _messageLabel, _spinner ]) [_content addSubview:v];
    _split = [[DQLSplitView alloc] initWithFrame:self.bounds];
    _split.vertical = YES;
    _split.dividerStyle = NSSplitViewDividerStyleThin;
    _split.delegate = self;
    _split.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [_split addSubview:_sidebarScroll];
    [_split addSubview:_content];
    [_split setHoldingPriority:NSLayoutPriorityDefaultHigh forSubviewAtIndex:0];
    [self addSubview:_split];
    _sidebarScroll.hidden = YES;
    _gridScroll.hidden = YES;
    _noticeBox.hidden = YES;
    return self;
}

- (NSScrollView *)scrollViewFor:(NSView *)view {
    NSScrollView *scroll = [[NSScrollView alloc] init];
    scroll.documentView = view;
    scroll.hasVerticalScroller = scroll.hasHorizontalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.borderType = NSNoBorder;
    return scroll;
}

- (BOOL)mouseDownCanMoveWindow { return NO; }

- (void)drawRect:(NSRect)dirty {
    [NSColor.windowBackgroundColor setFill];
    NSRectFill(dirty);
}

#pragma mark Layout

- (void)setFrameSize:(NSSize)size {
    BOOL first = self.frame.size.width == 0;
    [super setFrameSize:size];
    if (first) [_split setPosition:kSidebarWidth ofDividerAtIndex:0];
    [self showSidebar];
    self.needsLayout = YES;
}

// A single table needs no list, and a narrow window has no room for it.
- (void)showSidebar {
    BOOL hidden = _items.count == 0 || self.bounds.size.width < 420;
    if (_sidebarScroll.hidden == hidden) return;
    _sidebarScroll.hidden = hidden;
    [_split adjustSubviews];
    _split.needsDisplay = YES;
    if (!hidden) [_split setPosition:kSidebarWidth ofDividerAtIndex:0];
}

- (CGFloat)splitView:(NSSplitView *)split constrainMinCoordinate:(CGFloat)proposed ofSubviewAt:(NSInteger)index { return 120; }
- (CGFloat)splitView:(NSSplitView *)split constrainMaxCoordinate:(CGFloat)proposed ofSubviewAt:(NSInteger)index {
    return MAX(120, split.bounds.size.width - 240);
}
- (void)splitViewDidResizeSubviews:(NSNotification *)notification { [self layoutContent]; }

- (void)layout {
    [super layout];
    [self layoutContent];
}

- (void)layoutContent {
    NSRect all = _content.bounds;
    CGFloat width = all.size.width - 2 * kMargin, top = NSMaxY(all);
    if (width < 40) return;
    CGFloat right = 0;
    if (!_views.hidden) {
        [_views sizeToFit];
        right = _views.frame.size.width + 8;
        [_views setFrameOrigin:NSMakePoint(NSMaxX(all) - kMargin - _views.frame.size.width, top - 36)];
    }
    _title.frame = NSMakeRect(kMargin, top - 28, MAX(20, width - right), 19);
    _summaryLabel.frame = NSMakeRect(kMargin, top - 45, MAX(20, width - right), 15);
    top -= 52;
    if (!_noticeBox.hidden) {
        CGFloat height = ceil([_noticeLabel sizeThatFits:NSMakeSize(width - 16, 1000)].height);
        height = MIN(height, MAX(16, all.size.height / 3));
        _noticeBox.frame = NSMakeRect(kMargin, top - height - 8, width, height + 8);
        _noticeLabel.frame = NSMakeRect(8, 4, width - 16, height);
        top -= height + 16;
    }
    _gridScroll.frame = NSMakeRect(0, 0, all.size.width, MAX(0, top));
    CGFloat messageWidth = MIN(420, width);
    NSSize message = [_messageLabel sizeThatFits:NSMakeSize(messageWidth, 1000)];
    _messageLabel.frame = NSMakeRect(NSMidX(all) - messageWidth / 2, NSMidY(all) - message.height / 2, messageWidth, message.height);
    _spinner.frame = NSMakeRect(NSMidX(all) - 16, NSMidY(all) - 16, 32, 32);
}

#pragma mark Loading

- (NSString *)summary { return _summaryLabel.stringValue; }
- (NSString *)notice { return _noticeBox.hidden ? @"" : _noticeLabel.stringValue; }
- (NSString *)message { return _messageLabel.stringValue; }

- (void)setBusy:(BOOL)busy {
    _busy = busy;
    if (busy) [_spinner startAnimation:nil];
    else [_spinner stopAnimation:nil];
}

- (void)cancel {
    _stopped = _stopped || _busy;
    ++_generation;
    [_file cancel];
    _busy = NO;
    [_spinner stopAnimation:nil];
}

- (void)resume {
    if (!_stopped) return;
    if (_file) [self showItem:_shown structure:_views.selectedSegment == 1 completion:_completion];
    else [self loadURL:_url completion:_completion];
}

- (void)loadURL:(NSURL *)url completion:(void (^)(NSError *))completion {
    [self cancel];
    _stopped = NO;
    _url = url;
    _completion = completion;
    NSUInteger generation = _generation;
    _file = nil;
    _items = nil;
    _shown = nil;
    [_sidebar reloadData];
    [self showSidebar];
    [self showSheet:nil];
    _title.stringValue = url.lastPathComponent ?: @"";
    _messageLabel.stringValue = @"";
    self.busy = YES;
    dispatch_async(_queue, ^{
        NSError *error = nil;
        DQLFile *file = [DQLFile fileWithURL:url maxSeconds:10 error:&error];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (generation != self->_generation) return;
            if (!file) {
                self.busy = NO;
                [self showMessage:error.localizedDescription];
                self->_completion = nil;
                if (completion) completion(error);
                return;
            }
            [self showFile:file completion:completion];
        });
    });
}

- (void)showFile:(DQLFile *)file completion:(void (^)(NSError *))completion {
    _file = file;
    NSMutableArray<DQLItem *> *all = [NSMutableArray array], *roots = [NSMutableArray array], *path = [NSMutableArray array];
    for (NSInteger i = 0; i < file.nodeCount; ++i) {
        const DQLNode &node = file.nodes[i];
        DQLItem *item = [[DQLItem alloc] init];
        item.node = i;
        item.name = DQLString(node.name);
        item.detail = DQLString(node.detail);
        item.structure = DQLString(node.structure);
        item.kind = node.kind;
        item.children = [NSMutableArray array];
        while (path.count > node.depth) [path removeLastObject];
        [path.lastObject ? path.lastObject.children : roots addObject:item];
        [path addObject:item];
        [all addObject:item];
    }
    _items = roots;
    _filling = YES;
    [_sidebar reloadData];
    // Large trees open one level at a time.
    if (all.count <= 200) [_sidebar expandItem:nil expandChildren:YES];
    else for (DQLItem *item in roots) [_sidebar expandItem:item];
    [self showSidebar];
    [_sidebar sizeLastColumnToFit];
    DQLItem *first = all[(NSUInteger)file.firstNode];
    for (DQLItem *item in all) {  // above the first one, from the top
        if (item.node >= first.node) break;
        if ([self item:item contains:first]) [_sidebar expandItem:item];
    }
    NSInteger row = [_sidebar rowForItem:first];
    if (row >= 0) {
        [_sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)row] byExtendingSelection:NO];
        [_sidebar scrollRowToVisible:row];
    }
    _filling = NO;
    [self showItem:first structure:NO completion:completion];
}

- (BOOL)item:(DQLItem *)item contains:(DQLItem *)other {
    for (DQLItem *child in item.children)
        if (child == other || [self item:child contains:other]) return YES;
    return NO;
}

- (void)showItem:(DQLItem *)item structure:(BOOL)structure completion:(void (^)(NSError *))completion {
    [_file cancel];
    NSUInteger generation = ++_generation;
    _stopped = NO;
    _completion = completion;
    if (item != _shown) {
        _views.hidden = item.structure.length == 0;
        if (!_views.hidden) [_views setLabel:item.structure forSegment:1];
    }
    _views.selectedSegment = structure ? 1 : 0;
    _shown = item;
    _title.stringValue = item.name;
    _title.toolTip = item.name;
    DQLFile *file = _file;
    NSInteger node = item.node;
    uint64_t order = file.order;
    // Quick tables replace the last one directly; only slow ones show the spinner.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 5), dispatch_get_main_queue(), ^{
        if (generation != self->_generation || self->_shown != item || !self->_busy) return;
        [self showSheet:nil];
        [self->_spinner startAnimation:nil];
    });
    _busy = YES;
    _messageLabel.stringValue = @"";
    dispatch_async(_queue, ^{
        __block BOOL wanted = NO;
        dispatch_sync(dispatch_get_main_queue(), ^{ wanted = generation == self->_generation; });
        if (!wanted) return;
        NSError *error = nil;
        DQLSheet *sheet = [file sheetForNode:node structure:structure rows:kMaxRows columns:kMaxColumns maxSeconds:5 order:order error:&error];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (generation != self->_generation) return;
            self.busy = NO;
            [self showSheet:sheet];
            if (!sheet) [self showMessage:error.localizedDescription];
            self->_completion = nil;
            if (completion) completion(error);
        });
    });
}

- (void)showMessage:(NSString *)message {
    _messageLabel.stringValue = message ?: @"";
    [self layoutContent];
}

- (void)showSheet:(DQLSheet *)sheet {
    _sheet = nil;
    [_grid reloadData];
    while (_grid.tableColumns.count) [_grid removeTableColumn:_grid.tableColumns.lastObject];
    _gridScroll.hidden = sheet == nil;
    _summaryLabel.stringValue = sheet ? DQLString(sheet.table->summary) : @"";
    _summaryLabel.toolTip = _summaryLabel.stringValue;
    _noticeLabel.stringValue = sheet ? DQLString(sheet.table->notice) : @"";
    _noticeBox.hidden = _noticeLabel.stringValue.length == 0;
    if (_items.count == 0) _views.hidden = YES;
    _sheet = sheet;
    if (sheet) {
        const DQLTable *table = sheet.table;
        BOOL types = NO;
        if (table->firstRow >= 0) {
            NSString *last = [NSString stringWithFormat:@"%lld", table->firstRow + (int64_t)table->rowCount];
            [self addColumn:-1 name:@"" detail:@"" numeric:YES width:MAX(28, [self widthOf:last] + 14)];
        }
        for (size_t c = 0; c < table->columnCount; ++c) {
            const DQLColumn &column = table->columns[c];
            types = types || column.detail[0];
            [self addColumn:(NSInteger)c name:DQLString(column.name) detail:DQLString(column.detail) numeric:column.numeric width:[self widthOfColumn:c]];
        }
        DQLHeaderView *header = (DQLHeaderView *)_grid.headerView;
        header.height = types ? 28 : 24;
        [header setFrameSize:header.frame.size];
        [_gridScroll tile];
        [_grid reloadData];
        [_grid scrollPoint:NSMakePoint(0, -header.height)];
        if (table->rowCount == 0) _messageLabel.stringValue = @"There are no rows.";
    }
    [self layoutContent];
}

- (CGFloat)widthOf:(NSString *)text {
    return ceil([text sizeWithAttributes:@{NSFontAttributeName : _font}].width);
}

- (CGFloat)widthOfColumn:(size_t)c {
    const DQLTable *table = _sheet.table;
    const DQLColumn &column = table->columns[c];
    CGFloat width = [DQLString(column.name) sizeWithAttributes:@{NSFontAttributeName : [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold]}].width;
    width = MAX(width, MIN(130, [DQLString(column.detail) sizeWithAttributes:@{NSFontAttributeName : [NSFont systemFontOfSize:9]}].width));
    // Measuring is slow: only the first rows, and only texts that are not much shorter than the longest.
    size_t longest = 0;
    int measured = 0;
    for (size_t r = 0; r < MIN(table->rowCount, (size_t)100) && measured < 12; ++r) {
        const char *text = table->cells[r * table->columnCount + c].text;
        size_t length = strlen(text);
        if (length * 10 < longest * 9 || length == 0) continue;
        longest = MAX(longest, length);
        width = MAX(width, [self widthOf:DQLString(text)]);
        ++measured;
    }
    BOOL fewColumns = table->columnCount <= 3;
    return MAX(44, MIN(fewColumns ? 420 : 280, ceil(width) + 16));
}

- (void)addColumn:(NSInteger)index name:(NSString *)name detail:(NSString *)detail numeric:(BOOL)numeric width:(CGFloat)width {
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:[NSString stringWithFormat:@"%ld", (long)index]];
    DQLHeaderCell *cell = [[DQLHeaderCell alloc] initTextCell:name];
    cell.detail = detail;
    cell.alignment = numeric ? NSTextAlignmentRight : NSTextAlignmentLeft;
    column.headerCell = cell;
    column.headerToolTip = detail.length ? [NSString stringWithFormat:@"%@\n%@", name, detail] : name;
    column.minWidth = 24;
    column.maxWidth = 2000;
    column.width = width;
    [_grid addTableColumn:column];
}

- (void)switchView:(id)sender {
    if (_shown) [self showItem:_shown structure:_views.selectedSegment == 1 completion:nil];
}

#pragma mark Sidebar

- (NSInteger)outlineView:(NSOutlineView *)view numberOfChildrenOfItem:(DQLItem *)item {
    return (NSInteger)(item ? item.children : _items).count;
}
- (id)outlineView:(NSOutlineView *)view child:(NSInteger)index ofItem:(DQLItem *)item {
    return (item ? item.children : _items)[(NSUInteger)index];
}
- (BOOL)outlineView:(NSOutlineView *)view isItemExpandable:(DQLItem *)item { return item.children.count > 0; }

static NSImage *symbol(uint8_t kind) {
    if (@available(macOS 11, *)) {
        NSString *name = nil;
        switch (kind) {
            case DQLNodeTable: name = @"tablecells"; break;
            case DQLNodeView: name = @"eye"; break;
            case DQLNodeGroup: name = @"folder"; break;
            case DQLNodeDataset: name = @"square.grid.3x3"; break;
            case DQLNodeColumns: name = @"list.bullet"; break;
            case DQLNodeRowGroups: name = @"square.stack"; break;
            default: name = @"info.circle"; break;
        }
        return [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    }
    return nil;
}

- (NSView *)outlineView:(NSOutlineView *)view viewForTableColumn:(NSTableColumn *)column item:(DQLItem *)item {
    NSTableCellView *cell = [view makeViewWithIdentifier:@"item" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] init];
        cell.identifier = @"item";
        NSTextField *label = makeLabel(12, NSFontWeightRegular, NSColor.labelColor);
        NSImageView *image = [[NSImageView alloc] init];
        [cell addSubview:label];
        [cell addSubview:image];
        cell.textField = label;
        cell.imageView = image;
        image.translatesAutoresizingMaskIntoConstraints = label.translatesAutoresizingMaskIntoConstraints = NO;
        BOOL hasImage = symbol(0) != nil;
        [NSLayoutConstraint activateConstraints:@[
            [image.leadingAnchor constraintEqualToAnchor:cell.leadingAnchor constant:2],
            [image.centerYAnchor constraintEqualToAnchor:cell.centerYAnchor],
            [image.widthAnchor constraintEqualToConstant:hasImage ? 16 : 0],
            [label.leadingAnchor constraintEqualToAnchor:image.trailingAnchor constant:hasImage ? 5 : 0],
            [label.trailingAnchor constraintEqualToAnchor:cell.trailingAnchor constant:-2],
            [label.centerYAnchor constraintEqualToAnchor:cell.centerYAnchor],
        ]];
    }
    NSMutableAttributedString *text = [[NSMutableAttributedString alloc] initWithString:item.name attributes:@{
        NSFontAttributeName : [NSFont systemFontOfSize:12],
        NSForegroundColorAttributeName : NSColor.labelColor
    }];
    if (item.detail.length) {
        [text appendAttributedString:[[NSAttributedString alloc] initWithString:[@"  " stringByAppendingString:item.detail] attributes:@{
            NSFontAttributeName : [NSFont systemFontOfSize:10],
            NSForegroundColorAttributeName : NSColor.secondaryLabelColor
        }]];
    }
    NSMutableParagraphStyle *style = [[NSMutableParagraphStyle alloc] init];
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    [text addAttribute:NSParagraphStyleAttributeName value:style range:NSMakeRange(0, text.length)];
    cell.textField.attributedStringValue = text;
    cell.imageView.image = symbol(item.kind);
    if (@available(macOS 10.14, *)) cell.imageView.contentTintColor = NSColor.controlAccentColor;
    cell.toolTip = item.detail.length ? [NSString stringWithFormat:@"%@\n%@", item.name, item.detail] : item.name;
    return cell;
}

- (void)outlineViewSelectionDidChange:(NSNotification *)notification {
    if (_filling || _sidebar.selectedRow < 0) return;
    DQLItem *item = [_sidebar itemAtRow:_sidebar.selectedRow];
    if (item && item != _shown) [self showItem:item structure:NO completion:nil];
}

#pragma mark Rows

- (NSInteger)numberOfRowsInTableView:(NSTableView *)view { return _sheet ? (NSInteger)_sheet.table->rowCount : 0; }

- (NSView *)tableView:(NSTableView *)view viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    if (!_sheet) return nil;
    NSTableCellView *cell = [view makeViewWithIdentifier:@"cell" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, 100, 19)];
        cell.identifier = @"cell";
        NSTextField *label = makeLabel(12, NSFontWeightRegular, NSColor.labelColor);
        label.frame = NSMakeRect(4, 1, 92, 16);
        label.autoresizingMask = NSViewWidthSizable;
        [cell addSubview:label];
        cell.textField = label;
    }
    NSTextField *label = cell.textField;
    NSInteger c = column.identifier.integerValue;
    if (c < 0) {
        label.stringValue = [NSString stringWithFormat:@"%lld", _sheet.table->firstRow + row];
        label.font = [NSFont monospacedDigitSystemFontOfSize:10 weight:NSFontWeightRegular];
        label.textColor = NSColor.tertiaryLabelColor;
        label.alignment = NSTextAlignmentRight;
        cell.toolTip = nil;
        return cell;
    }
    uint8_t kind = _sheet.table->cells[(size_t)row * _sheet.table->columnCount + (size_t)c].kind;
    NSString *text = [_sheet textAtRow:row column:c];
    label.stringValue = text;
    label.font = kind == DQLCellNull ? _nullFont : _font;
    label.textColor = kind == DQLCellNull   ? NSColor.tertiaryLabelColor
                      : kind == DQLCellBlob ? NSColor.secondaryLabelColor
                      : kind == DQLCellBad  ? NSColor.systemRedColor
                                            : NSColor.labelColor;
    BOOL right = kind == DQLCellNumber || (kind == DQLCellNull && _sheet.table->columns[c].numeric);
    label.alignment = right ? NSTextAlignmentRight : NSTextAlignmentLeft;
    cell.toolTip = text.length > 12 ? text : nil;
    return cell;
}

@end
