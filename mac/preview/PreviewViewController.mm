#import <Cocoa/Cocoa.h>
#import <Quartz/Quartz.h>
#import <os/log.h>

#import "DQLViewerView.h"

// Named in Info.plist.
@interface PreviewViewController : NSViewController <QLPreviewingController>
@end

@implementation PreviewViewController

- (void)loadView {
    self.view = [[DQLViewerView alloc] initWithFrame:NSMakeRect(0, 0, 900, 640)];
    self.preferredContentSize = NSMakeSize(900, 640);
}

- (void)preparePreviewOfFileAtURL:(NSURL *)url completionHandler:(void (^)(NSError *))handler {
    os_log_t log = os_log_create("io.github.furkansariboga.DataQuickLook", "preview");
    os_log(log, "Preparing a preview (.%{public}@)", url.pathExtension.lowercaseString);
    // Quick Look shows nothing until the handler runs. Wait a moment, so that
    // small files appear at once, but then let the spinner be seen.
    __block void (^pending)(NSError *) = handler;
    void (^ready)(void) = ^{
        if (pending) pending(nil);
        pending = nil;
    };
    [(DQLViewerView *)self.view loadURL:url
                             completion:^(NSError *error) {
                                 // The view shows the message itself.
                                 if (error) os_log_error(log, "The file can't be shown: %{public}@", error.localizedDescription);
                                 else os_log(log, "Showing the file");
                                 ready();
#ifdef DQL_DIAGNOSTICS
                                 [self logPicture];
#endif
                             }];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC * 4 / 10), dispatch_get_main_queue(), ready);
}

#ifdef DQL_DIAGNOSTICS
// For tests/verify_quicklook.py.
- (void)logPicture {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        NSBitmapImageRep *rep = [self.view bitmapImageRepForCachingDisplayInRect:self.view.bounds];
        [self.view cacheDisplayInRect:self.view.bounds toBitmapImageRep:rep];
        NSString *text = [[rep representationUsingType:NSBitmapImageFileTypeJPEG properties:@{NSImageCompressionFactor : @.6}] base64EncodedStringWithOptions:0];
        os_log_t log = os_log_create("io.github.furkansariboga.DataQuickLook", "preview");
        for (NSUInteger i = 0, n = 0; i < text.length; i += 800, ++n)
            os_log(log, "picture %{public}lu %{public}@", (unsigned long)n, [text substringWithRange:NSMakeRange(i, MIN((NSUInteger)800, text.length - i))]);
        os_log(log, "picture end");
    });
}
#endif

- (void)viewWillAppear {
    [super viewWillAppear];
    [(DQLViewerView *)self.view resume];
}

- (void)viewDidDisappear {
    [super viewDidDisappear];
    [(DQLViewerView *)self.view cancel];
}

@end
