# Helpers and app are built against the same pinned SDK and CPU. The
# packaging stage signs from inside out before hashing the inventory.
if(NOT CMAKE_OSX_ARCHITECTURES MATCHES "^(arm64|x86_64)$")
  message(FATAL_ERROR "Build a single native macOS architecture")
endif()
set(CEF_APP "${CEF_TARGET_OUT_DIR}/${CEF_TARGET}.app")
if(TAO_POSIX_RELEASE)
  set(BUNDLE_ID "com.taomni.browser")
else()
  set(BUNDLE_ID "com.taomni.app.qa.browserengine")
endif()
add_executable(${CEF_TARGET} MACOSX_BUNDLE macos/main.mm macos/system_capture.mm posix/entry.cc
  $<TARGET_OBJECTS:tao_browser_page>)
SET_EXECUTABLE_TARGET_PROPERTIES(${CEF_TARGET})
target_link_libraries(${CEF_TARGET} libcef_dll_wrapper ${CEF_STANDARD_LIBS} iconv
  "-framework AVFoundation" "-framework CoreGraphics")
set_target_properties(${CEF_TARGET} PROPERTIES
  MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/macos/browser.plist.in"
  MACOSX_BUNDLE_GUI_IDENTIFIER "${BUNDLE_ID}"
  MACOSX_BUNDLE_BUNDLE_NAME "${CEF_TARGET}"
  RUNTIME_OUTPUT_DIRECTORY "${CEF_TARGET_OUT_DIR}")
add_custom_command(TARGET ${CEF_TARGET} PRE_LINK
  COMMAND "${CMAKE_COMMAND}" -E rm -rf
    "$<TARGET_BUNDLE_DIR:${CEF_TARGET}>/Contents/Frameworks/Chromium Embedded Framework.framework"
  VERBATIM)
COPY_MAC_FRAMEWORK("${CEF_TARGET}" "${CEF_BINARY_DIR}" "${CEF_APP}")
foreach(row IN LISTS CEF_HELPER_APP_SUFFIXES)
  string(REPLACE ":" ";" pieces "${row}")
  list(GET pieces 0 suffix)
  list(GET pieces 1 target_suffix)
  list(GET pieces 2 id_suffix)
  set(helper "browser_helper${target_suffix}")
  set(name "${CEF_TARGET} Helper${suffix}")
  add_executable(${helper} MACOSX_BUNDLE macos/helper.cc)
  SET_EXECUTABLE_TARGET_PROPERTIES(${helper})
  target_compile_features(${helper} PRIVATE cxx_std_20)
  target_compile_definitions(${helper} PRIVATE CEF_API_VERSION=15800 CEF_USE_SANDBOX)
  if(TAO_QA_MEDIA_SOURCE)
    target_compile_definitions(${helper} PRIVATE TAO_QA_MEDIA_SOURCE)
  endif()
  target_link_libraries(${helper} libcef_dll_wrapper ${CEF_STANDARD_LIBS})
  set_target_properties(${helper} PROPERTIES OUTPUT_NAME "${name}"
    RUNTIME_OUTPUT_DIRECTORY "${CEF_TARGET_OUT_DIR}"
    MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/macos/helper.plist.in"
    MACOSX_BUNDLE_GUI_IDENTIFIER "${BUNDLE_ID}.helper${id_suffix}")
  add_dependencies(${CEF_TARGET} ${helper})
  add_custom_command(TARGET ${CEF_TARGET} POST_BUILD
    COMMAND "${CMAKE_COMMAND}" -E copy_directory
    "$<TARGET_BUNDLE_DIR:${helper}>" "${CEF_APP}/Contents/Frameworks/${name}.app"
    VERBATIM)
endforeach()
