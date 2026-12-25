# Builds the app with its extensions, and the tests. Use scripts/build.sh, which
# also packs the result.
cmake_minimum_required(VERSION 3.20)

set(CMAKE_OSX_DEPLOYMENT_TARGET 10.15 CACHE STRING "")
set(CMAKE_OSX_ARCHITECTURES "arm64;x86_64" CACHE STRING "")
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release CACHE STRING "" FORCE)
endif()
project(DataQuickLook VERSION 1.0.1 LANGUAGES C CXX OBJCXX)

option(DQL_DIAGNOSTICS "The preview extension logs a picture of what it shows. Only for tests." OFF)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_OBJCXX_STANDARD 17)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_OBJCXX_VISIBILITY_PRESET hidden)
set(CMAKE_BUILD_RPATH_USE_ORIGIN OFF)
# New SDKs warn that their libc++ is meant for macOS 11 and later. What is used
# of it here exists in 10.15.
add_compile_options("SHELL:-Wno-\\#warnings")
add_link_options(LINKER:-no_warn_duplicate_libraries)
# No path of the build machine may end up in the binaries.
add_compile_options("-ffile-prefix-map=${CMAKE_SOURCE_DIR}/=" -Wall -Wextra -Wno-unused-parameter "$<$<COMPILE_LANGUAGE:OBJCXX>:-fobjc-arc>")

# The Rust core, one library per architecture, then joined.
find_program(CARGO cargo REQUIRED)
file(GLOB rust_sources CONFIGURE_DEPENDS core/src/*.rs)
set(slices)
foreach(arch ${CMAKE_OSX_ARCHITECTURES})
  string(REPLACE arm64 aarch64 rust_arch ${arch})
  set(minimum ${CMAKE_OSX_DEPLOYMENT_TARGET})
  if(arch STREQUAL arm64)
    set(minimum 11.0)
  endif()
  set(slice ${CMAKE_BINARY_DIR}/cargo/${rust_arch}-apple-darwin/release/libdata_core.a)
  list(APPEND slices ${slice})
  add_custom_command(
    OUTPUT ${slice}
    COMMAND ${CMAKE_COMMAND} -E env MACOSX_DEPLOYMENT_TARGET=${minimum} CARGO=${CARGO}
            ${CMAKE_SOURCE_DIR}/scripts/build-core.sh ${rust_arch}-apple-darwin ${CMAKE_BINARY_DIR}/cargo-${rust_arch} ${slice}
    DEPENDS ${rust_sources} core/Cargo.toml core/Cargo.lock scripts/build-core.sh
    VERBATIM)
endforeach()
set(core_library ${CMAKE_BINARY_DIR}/libdata_core.a)
add_custom_command(OUTPUT ${core_library} COMMAND lipo -create ${slices} -output ${core_library} DEPENDS ${slices} VERBATIM)
add_custom_target(core_build DEPENDS ${core_library})
# The app and both extensions share this library.
file(WRITE ${CMAKE_BINARY_DIR}/empty.c "")
set(exports ${CMAKE_SOURCE_DIR}/core/include/data_core.exports)
add_library(core SHARED ${CMAKE_BINARY_DIR}/empty.c)
add_dependencies(core core_build)
set_target_properties(core PROPERTIES OUTPUT_NAME DataCore INSTALL_NAME_DIR "@rpath" BUILD_WITH_INSTALL_NAME_DIR ON
                      LINK_DEPENDS "${exports};${core_library}")
target_include_directories(core PUBLIC core/include)
target_link_libraries(core PRIVATE ${core_library})
target_link_options(core PRIVATE "LINKER:-exported_symbols_list,${exports}" LINKER:-dead_strip)

add_library(shared STATIC mac/shared/DQLFile.mm mac/shared/DQLThumbnail.mm mac/shared/DQLViewerView.mm)
target_include_directories(shared PUBLIC mac/shared)
target_link_libraries(shared PUBLIC core "-framework Cocoa")
target_compile_options(shared PRIVATE -fapplication-extension)

# Bundles
find_package(Python3 REQUIRED COMPONENTS Interpreter)
execute_process(COMMAND ${Python3_EXECUTABLE} ${CMAKE_SOURCE_DIR}/scripts/make-plists.py ${PROJECT_VERSION} ${CMAKE_BINARY_DIR}
                COMMAND_ERROR_IS_FATAL ANY)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS scripts/make-plists.py)

function(add_extension name source)
  add_executable(${name} MACOSX_BUNDLE ${source})
  set_target_properties(${name} PROPERTIES BUNDLE_EXTENSION appex BUILD_RPATH "@executable_path/../../../../Frameworks" MACOSX_BUNDLE_INFO_PLIST ${CMAKE_BINARY_DIR}/${name}-Info.plist)
  target_compile_options(${name} PRIVATE -fapplication-extension)
  target_link_options(${name} PRIVATE -fapplication-extension "LINKER:-e,_NSExtensionMain" LINKER:-dead_strip)
  target_link_libraries(${name} PRIVATE shared ${ARGN})
endfunction()
add_extension(Preview mac/preview/PreviewViewController.mm "-framework Quartz")
add_extension(Thumbnail mac/thumbnail/ThumbnailProvider.mm "-framework QuickLookThumbnailing")
if(DQL_DIAGNOSTICS)
  target_compile_definitions(Preview PRIVATE DQL_DIAGNOSTICS)
endif()

set(icon packaging/icon/AppIcon.icns)
set_source_files_properties(${icon} PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
add_executable(DataQuickLook MACOSX_BUNDLE mac/app/main.mm ${icon})
set_target_properties(DataQuickLook PROPERTIES BUILD_RPATH "@executable_path/../Frameworks" MACOSX_BUNDLE_INFO_PLIST ${CMAKE_BINARY_DIR}/App-Info.plist)
target_link_libraries(DataQuickLook PRIVATE shared)
target_link_options(DataQuickLook PRIVATE LINKER:-dead_strip)

# Tests and tools
enable_testing()
add_executable(data-dump tests/dump.cpp)
target_link_libraries(data-dump PRIVATE core)
add_executable(fuzz tests/fuzz.cpp)
target_link_libraries(fuzz PRIVATE core)
add_executable(viewer-test tests/viewer_test.mm mac/preview/PreviewViewController.mm)
target_link_libraries(viewer-test PRIVATE shared "-framework Quartz")
add_executable(quicklook-host tests/quicklook_host.mm)
target_link_libraries(quicklook-host PRIVATE "-framework Cocoa" "-framework Quartz" "-framework QuickLookThumbnailing")
target_compile_options(quicklook-host PRIVATE -Wno-deprecated-declarations)

set(samples ${CMAKE_BINARY_DIR}/samples)
add_test(NAME samples COMMAND ${Python3_EXECUTABLE} ${CMAKE_SOURCE_DIR}/tests/make_samples.py ${samples})
set_tests_properties(samples PROPERTIES FIXTURES_SETUP samples)
foreach(arch ${CMAKE_OSX_ARCHITECTURES})
  add_test(NAME compare-${arch} COMMAND ${Python3_EXECUTABLE} ${CMAKE_SOURCE_DIR}/tests/compare.py ${samples} arch -${arch} $<TARGET_FILE:data-dump>)
  add_test(NAME fuzz-${arch} COMMAND arch -${arch} $<TARGET_FILE:fuzz> ${samples} ${CMAKE_BINARY_DIR}/fuzz-${arch} 20)
  add_test(NAME viewer-${arch} COMMAND arch -${arch} $<TARGET_FILE:viewer-test> ${samples} ${CMAKE_BINARY_DIR}/pictures-${arch})
  add_test(NAME loading-${arch} COMMAND arch -${arch} $<TARGET_FILE:viewer-test> ${samples} loading)
  set_tests_properties(compare-${arch} fuzz-${arch} viewer-${arch} loading-${arch} PROPERTIES FIXTURES_REQUIRED samples TIMEOUT 300)
endforeach()
add_test(NAME scripts COMMAND ${CMAKE_SOURCE_DIR}/tests/scripts_test.sh ${CMAKE_BINARY_DIR})
set_tests_properties(scripts PROPERTIES TIMEOUT 120)
