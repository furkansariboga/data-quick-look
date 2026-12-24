#import <AppKit/AppKit.h>
#import <QuickLookThumbnailing/QuickLookThumbnailing.h>

#import "DQLThumbnail.h"

// Named in Info.plist.
@interface ThumbnailProvider : QLThumbnailProvider
@end

@implementation ThumbnailProvider

- (void)provideThumbnailForFileRequest:(QLFileThumbnailRequest *)request
                     completionHandler:(void (^)(QLThumbnailReply *, NSError *))handler {
    NSError *error = nil;
    DQLThumbnail *thumbnail = [DQLThumbnail thumbnailWithURL:request.fileURL error:&error];
    if (!thumbnail) {
        handler(nil, error ?: [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileReadUnknownError userInfo:nil]);
        return;
    }
    CGFloat side = MIN(request.maximumSize.width, request.maximumSize.height);
    handler([QLThumbnailReply replyWithContextSize:NSMakeSize(side, side)
                                      drawingBlock:^BOOL(CGContextRef context) {
                                          // The context is in pixels, not in points, on some systems.
                                          [thumbnail drawInContext:context rect:CGContextGetClipBoundingBox(context) points:side];
                                          return YES;
                                      }],
            nil);
}

@end
