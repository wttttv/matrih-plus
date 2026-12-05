#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#import <ImageIO/ImageIO.h>

// Return recognized lines with pixel bounds in Android's top-left coordinate system.
char *matrih_story_lines(const unsigned char *bytes, size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
        if (!source) return NULL;
        CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
        CFRelease(source);
        if (!image) return NULL;
        CGFloat width = CGImageGetWidth(image), height = CGImageGetHeight(image);
        size_t halfWidth=MAX(1,(size_t)(width/2)), halfHeight=MAX(1,(size_t)(height/2));
        CGColorSpaceRef colors=CGColorSpaceCreateDeviceRGB();
        CGContextRef canvas=CGBitmapContextCreate(NULL,halfWidth,halfHeight,8,0,colors,kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(colors);
        if (!canvas) {CGImageRelease(image);return NULL;}
        CGContextDrawImage(canvas,CGRectMake(0,0,halfWidth,halfHeight),image);
        CGImageRelease(image);
        image=CGBitmapContextCreateImage(canvas);
        CGContextRelease(canvas);
        if (!image) return NULL;
        VNRecognizeTextRequest *request = [VNRecognizeTextRequest new];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        if (@available(macOS 13.0, *)) request.automaticallyDetectsLanguage = YES;
        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
        BOOL success = [handler performRequests:@[request] error:nil];
        CGImageRelease(image);
        if (!success) return NULL;
        NSMutableArray *lines = [NSMutableArray array];
        for (VNRecognizedTextObservation *observation in request.results) {
            VNRecognizedText *candidate = [observation topCandidates:1].firstObject;
            if (!candidate) continue;
            CGRect box = observation.boundingBox;
            CGFloat lo=CGFLOAT_MAX,hi=-CGFLOAT_MAX;
            NSString *value=candidate.string;
            for (NSUInteger i=0;i<value.length;) {
                NSRange range=[value rangeOfComposedCharacterSequenceAtIndex:i];
                i=NSMaxRange(range);
                NSString *part=[value substringWithRange:range];
                if (![part stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) continue;
                VNRectangleObservation *glyph=[candidate boundingBoxForRange:range error:nil];
                if (glyph){CGFloat x=CGRectGetMidX(glyph.boundingBox)*width;lo=MIN(lo,x);hi=MAX(hi,x);}
            }
            NSInteger center=lo<=hi?(NSInteger)round((lo+hi)/2):(NSInteger)(CGRectGetMidX(box)*width);
            [lines addObject:@{@"text":candidate.string, @"confidence":@(candidate.confidence),
                @"x":@(center), @"y":@((NSInteger)((1-CGRectGetMidY(box))*height))}];
        }
        NSData *json=[NSJSONSerialization dataWithJSONObject:lines options:0 error:nil];
        return json ? strdup([[[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding] UTF8String]) : NULL;
    }
}
