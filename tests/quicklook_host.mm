// Shows a file in the system's own Quick Look view, which runs the installed
// extension in its separate process, and asks Finder's service for a thumbnail:
//
//   quicklook-host preview <file> [seconds]
//   quicklook-host thumbnail <file> <out.png> [points]
//
// Needs no permission for screen recording or accessibility. With a
// DQL_DIAGNOSTICS build installed, the extension logs a picture of its view.
#import <Cocoa/Cocoa.h>
#import <Quartz/Quartz.h>
#import <QuickLookThumbnailing/QuickLookThumbnailing.h>

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc < 3) return 64;
        BOOL thumbnail = !strcmp(argv[1], "thumbnail");
        [NSApplication sharedApplication];
        NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
        NSURL *url = [NSURL fileURLWithPath:@(argv[2])];
        NSString *type = nil;
        [url getResourceValue:&type forKey:NSURLTypeIdentifierKey error:nil];
        printf("type %s\n", type.UTF8String);
        if (thumbnail) {
            if (argc < 4) return 64;
            CGFloat side = argc > 4 ? atof(argv[4]) : 256;
            __block int result = -1;
            QLThumbnailGenerationRequest *request = [[QLThumbnailGenerationRequest alloc]
                initWithFileAtURL:url size:NSMakeSize(side, side) scale:2 representationTypes:QLThumbnailGenerationRequestRepresentationTypeThumbnail];
            [QLThumbnailGenerator.sharedGenerator generateBestRepresentationForRequest:request
                completionHandler:^(QLThumbnailRepresentation *thumbnail, NSError *error) {
                    if (thumbnail) {
                        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:thumbnail.CGImage];
                        [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:@(argv[3]) atomically:YES];
                        printf("thumbnail %ld x %ld\n", (long)rep.pixelsWide, (long)rep.pixelsHigh);
                    } else printf("no thumbnail: %s\n", error.localizedDescription.UTF8String);
                    result = thumbnail ? 0 : 1;
                }];
            NSDate *end = [NSDate dateWithTimeIntervalSinceNow:20];
            while (result < 0 && end.timeIntervalSinceNow > 0) [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.05]];
            if (result < 0) printf("no answer in 20 s\n");
            return result != 0;
        }
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(80, 80, 900, 600) styleMask:NSWindowStyleMaskTitled
                                                         backing:NSBackingStoreBuffered defer:NO];
        window.ignoresMouseEvents = YES;  // a real mouse must not change the result
        QLPreviewView *preview = [[QLPreviewView alloc] initWithFrame:NSMakeRect(0, 0, 900, 600) style:QLPreviewViewStyleNormal];
        window.contentView = preview;
        [window orderFrontRegardless];
        preview.previewItem = url;
        NSDate *end = [NSDate dateWithTimeIntervalSinceNow:argc > 3 ? atof(argv[3]) : 6];
        while (end.timeIntervalSinceNow > 0) {
            NSEvent *e = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:end inMode:NSDefaultRunLoopMode dequeue:YES];
            if (e) [NSApp sendEvent:e];
        }
        [preview close];
    }
    return 0;
}
