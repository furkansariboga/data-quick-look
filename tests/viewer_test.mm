// Loads files into the viewer, uses its controls, and checks and saves what it
// shows: viewer-test <samples> <directory for pictures>
// Or stops and continues loading: viewer-test <samples> loading
#import <Cocoa/Cocoa.h>
#import <Quartz/Quartz.h>

#import "DQLThumbnail.h"
#import "DQLViewerView.h"

static int failures = 0;
#define CHECK(condition)                                                                       \
    do {                                                                                       \
        if (!(condition)) ++failures, printf("line %d: failed: %s\n", __LINE__, #condition); \
    } while (0)

static DQLViewerView *viewer;
static NSString *samples, *pictures;

static bool wait(BOOL (^done)(void)) {
    NSDate *limit = [NSDate dateWithTimeIntervalSinceNow:30];
    while (!done() && limit.timeIntervalSinceNow > 0) [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.01]];
    return done();
}
static NSError *load(NSString *name) {
    __block NSError *result = nil;
    __block BOOL done = NO;
    [viewer loadURL:[NSURL fileURLWithPath:[samples stringByAppendingPathComponent:name]] completion:^(NSError *error) { result = error; done = YES; }];
    CHECK(wait(^{ return done; }));
    return result;
}
static NSBitmapImageRep *picture(NSString *name) {
    [viewer layoutSubtreeIfNeeded];
    [viewer.window display];
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr pixelsWide:(NSInteger)(viewer.bounds.size.width * 2)
        pixelsHigh:(NSInteger)(viewer.bounds.size.height * 2) bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
        colorSpaceName:NSCalibratedRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    rep.size = viewer.bounds.size;  // two pixels per point
    [viewer cacheDisplayInRect:viewer.bounds toBitmapImageRep:rep];
    [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:[pictures stringByAppendingPathComponent:name] atomically:YES];
    return rep;
}
static void select(NSInteger row) {
    [viewer.sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)row] byExtendingSelection:NO];
    CHECK(wait(^{ return (BOOL)!viewer.busy; }));
}
static NSString *cell(NSInteger row, NSInteger column) {
    return [(NSTableCellView *)[viewer.grid viewAtColumn:column row:row makeIfNecessary:YES] textField].stringValue;
}

static NSBitmapImageRep *thumbnail(NSString *name, NSInteger pixels, CGFloat points, NSString *output) {
    NSError *error = nil;
    DQLThumbnail *t = [DQLThumbnail thumbnailWithURL:[NSURL fileURLWithPath:[samples stringByAppendingPathComponent:name]] error:&error];
    if (!t) return nil;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr pixelsWide:pixels pixelsHigh:pixels bitsPerSample:8
        samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSCalibratedRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    [t drawInContext:[NSGraphicsContext graphicsContextWithBitmapImageRep:rep].CGContext rect:CGRectMake(0, 0, pixels, pixels) points:points];
    [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:[pictures stringByAppendingPathComponent:output] atomically:YES];
    return rep;
}

static void testLoading() {
    // A cancel right before the reader starts still ends a view without an end.
    for (int i = 0; i < 5 && !failures; ++i) {
        CHECK(load(@"odd.db") == nil);
        NSInteger row = 0;
        while (row < viewer.sidebar.numberOfRows && ![[[viewer.sidebar itemAtRow:row] valueForKey:@"name"] isEqual:@"endless"]) ++row;
        CHECK(row < viewer.sidebar.numberOfRows);
        [viewer.sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)row] byExtendingSelection:NO];
        usleep(20000);  // the reader now asks the main thread whether to start
        __block BOOL cancelled = NO;
        dispatch_async(dispatch_get_main_queue(), ^{ [viewer cancel]; cancelled = YES; });
        CHECK(wait(^{ return cancelled; }));
        // Nothing here cancels a second time, as a new load would.
        __block BOOL idle = NO;
        NSDate *start = [NSDate date];
        dispatch_async([viewer valueForKey:@"_queue"], ^{ dispatch_async(dispatch_get_main_queue(), ^{ idle = YES; }); });
        CHECK(wait(^{ return idle; }));
        CHECK(-start.timeIntervalSinceNow < 3);
    }

    // A preview that disappears while it loads continues when it appears again.
    for (NSNumber *delay in @[ @0, @.05, @.3 ]) {
        NSViewController<QLPreviewingController> *preview = [[NSClassFromString(@"PreviewViewController") alloc] init];
        DQLViewerView *shown = (DQLViewerView *)preview.view;
        [preview preparePreviewOfFileAtURL:[NSURL fileURLWithPath:[samples stringByAppendingPathComponent:@"many.h5"]] completionHandler:^(NSError *) {}];
        [preview viewWillAppear];
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:delay.doubleValue]];
        [preview viewDidDisappear];
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.1]];
        CHECK(!shown.busy);
        [preview viewWillAppear];
        CHECK(wait(^{ return (BOOL)(!shown.busy && shown.summary.length > 0); }));
        // A finished one stays as it is.
        [preview viewDidDisappear];
        [preview viewWillAppear];
        CHECK(!shown.busy && shown.summary.length > 0);
    }
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc != 3) return 64;
        samples = @(argv[1]);
        pictures = @(argv[2]);
        if (![pictures isEqual:@"loading"]) [NSFileManager.defaultManager createDirectoryAtPath:pictures withIntermediateDirectories:YES attributes:nil error:nil];
        [NSApplication sharedApplication];
        NSApp.activationPolicy = NSApplicationActivationPolicyProhibited;
        NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 900, 560) styleMask:NSWindowStyleMaskTitled
                                                         backing:NSBackingStoreBuffered defer:NO];
        viewer = [[DQLViewerView alloc] initWithFrame:NSMakeRect(0, 0, 900, 560)];
        window.contentView = viewer;

        if ([pictures isEqual:@"loading"]) {
            testLoading();
            printf(failures ? "%d checks failed\n" : "all checks passed\n", failures);
            return failures != 0;
        }

        // Every sample gives rows or a sentence, never nothing.
        for (NSString *name in [[NSFileManager.defaultManager contentsOfDirectoryAtPath:samples error:nil] sortedArrayUsingSelector:@selector(compare:)]) {
            NSString *e = name.pathExtension;
            if (![@[ @"sqlite", @"sqlite3", @"db", @"db3", @"parquet", @"pq", @"h5", @"hdf5", @"hdf", @"nc4" ] containsObject:e]) continue;
            NSError *error = load(name);
            CHECK(!viewer.busy);
            if (error) CHECK(viewer.message.length > 10 && viewer.grid.numberOfRows == 0);
            else CHECK((viewer.summary.length > 0 || viewer.grid.numberOfRows > 0) && viewer.sidebar.numberOfRows > 0 && viewer.sidebar.selectedRow >= 0);
            if (failures) return printf("%s\n", name.UTF8String), 1;
        }

        CHECK(load(@"workshop.sqlite") == nil);
        CHECK(viewer.grid.numberOfRows > 0 && viewer.grid.numberOfColumns > 1);
        CHECK([cell(0, 0) isEqual:@"1"]);
        picture(@"sqlite.png");
        // The second view, and back.
        CHECK(!viewer.views.hidden);
        NSInteger columns = viewer.grid.numberOfColumns;
        viewer.views.selectedSegment = 1;
        [viewer.views sendAction:viewer.views.action to:viewer.views.target];
        CHECK(viewer.busy && wait(^{ return (BOOL)!viewer.busy; }));
        CHECK(viewer.grid.numberOfRows == columns - 1);
        picture(@"sqlite-columns.png");
        // Another table shows its data first.
        select((viewer.sidebar.selectedRow + 1) % viewer.sidebar.numberOfRows);
        CHECK(viewer.views.selectedSegment == 0);
        picture(@"sqlite-second.png");
        // Many quick choices: only the last one counts.
        for (NSInteger i = 0; i < viewer.sidebar.numberOfRows; ++i)
            [viewer.sidebar selectRowIndexes:[NSIndexSet indexSetWithIndex:(NSUInteger)i] byExtendingSelection:NO];
        select(0);
        NSString *summary = viewer.summary;
        [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.5]];
        CHECK([viewer.summary isEqual:summary] && !viewer.busy);

        CHECK(load(@"types.parquet") == nil);
        picture(@"parquet.png");
        CHECK(load(@"wide.sqlite3") == nil);
        CHECK(viewer.notice.length > 0);
        picture(@"notice.png");
        CHECK(load(@"tensile.h5") == nil);
        picture(@"hdf5.png");
        CHECK(load(@"hdf4.hdf") != nil);
        CHECK([viewer.message containsString:@"HDF4"]);
        picture(@"message.png");
        if (@available(macOS 10.14, *)) {
            viewer.appearance = window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
            CHECK(load(@"tensile.h5") == nil);
            picture(@"dark.png");
            viewer.appearance = window.appearance = nil;
        }

        // A new file while the last one still loads.
        __block int first = 0, second = 0;
        [viewer loadURL:[NSURL fileURLWithPath:[samples stringByAppendingPathComponent:@"many.h5"]] completion:^(NSError *) { ++first; }];
        [viewer loadURL:[NSURL fileURLWithPath:[samples stringByAppendingPathComponent:@"names.pq"]] completion:^(NSError *) { ++second; }];
        CHECK(wait(^{ return (BOOL)(second > 0); }));
        CHECK(first == 0 && second == 1);
        [viewer cancel];

        // Quick Look keeps the keyboard, and the first click works.
        for (NSView *v in @[ viewer.sidebar, viewer.grid, viewer.views ]) CHECK(!v.acceptsFirstResponder && [v acceptsFirstMouse:nil]);

        CHECK(load(@"workshop.sqlite") == nil);
        for (NSNumber *width in @[ @200, @430, @1600, @60, @900 ]) {  // a Finder column, a full screen
            [window setContentSize:NSMakeSize(width.doubleValue, 400)];
            picture([NSString stringWithFormat:@"width-%@.png", width]);
        }
        CHECK(load(@"missing.db") != nil);

        for (NSString *name in @[ @"workshop.sqlite", @"types.parquet", @"tensile.h5" ])
            for (NSNumber *points in @[ @16, @32, @64, @128, @256 ])
                CHECK(thumbnail(name, points.integerValue * 2, points.doubleValue, [NSString stringWithFormat:@"thumbnail-%@-%@.png", name.pathExtension, points]) != nil);
        CHECK(thumbnail(@"no-rows.parquet", 256, 128, @"thumbnail-empty.png") != nil);
        CHECK(thumbnail(@"hdf4.hdf", 256, 128, @"none.png") == nil);
        CHECK(thumbnail(@"random.sqlite", 256, 128, @"none.png") == nil);
    }
    printf(failures ? "%d checks failed\n" : "all checks passed\n", failures);
    return failures != 0;
}
