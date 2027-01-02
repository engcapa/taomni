# Each role has its own signed image. Both modes use the same architecture
# and sealed CEF framework, installed only in the selected execution tree.
if(NOT CMAKE_OSX_ARCHITECTURES MATCHES "^(arm64|x86_64)$")
  message(FATAL_ERROR "Build a single native macOS architecture")
endif()

function(tao_browser_bundle target out_dir identifier diagnostic)
  set(bundle "${out_dir}/taomni_browser.app")
  add_executable(${target} MACOSX_BUNDLE macos/main.mm macos/system_capture.mm posix/entry.cc
    $<TARGET_OBJECTS:tao_browser_page>)
  SET_EXECUTABLE_TARGET_PROPERTIES(${target})
  target_compile_features(${target} PRIVATE cxx_std_20)
  target_compile_definitions(${target} PRIVATE CEF_API_VERSION=15800 CEF_USE_SANDBOX)
  target_link_libraries(${target} libcef_dll_wrapper ${CEF_STANDARD_LIBS} iconv
    "-framework AVFoundation" "-framework CoreGraphics" "-framework Security")
  set_target_properties(${target} PROPERTIES
    MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/macos/browser.plist.in"
    MACOSX_BUNDLE_GUI_IDENTIFIER "${identifier}"
    MACOSX_BUNDLE_BUNDLE_NAME taomni_browser
    OUTPUT_NAME taomni_browser
    RUNTIME_OUTPUT_DIRECTORY "${out_dir}")
  add_custom_command(TARGET ${target} PRE_LINK
    COMMAND "${CMAKE_COMMAND}" -E rm -rf "$<TARGET_BUNDLE_DIR:${target}>/Contents/Frameworks"
    VERBATIM)
  if(diagnostic)
    target_compile_definitions(${target} PRIVATE TAO_MAC_DIAGNOSTIC)
    if(TAO_POSIX_RELEASE)
      target_compile_definitions(${target} PRIVATE TAO_MAC_SIGNED_RELEASE)
    endif()
  else()
    if(TAO_QA_RELAY_ONLY)
      target_compile_definitions(${target} PRIVATE TAO_QA_RELAY_ONLY)
    endif()
    if(TAO_QA_FAILURE_PROBES)
      target_compile_definitions(${target} PRIVATE TAO_QA_FAILURE_PROBES)
    endif()
    COPY_MAC_FRAMEWORK("${target}" "${CEF_BINARY_DIR}" "${bundle}")
  endif()
  foreach(row IN LISTS CEF_HELPER_APP_SUFFIXES)
    string(REPLACE ":" ";" pieces "${row}")
    list(GET pieces 0 suffix)
    list(GET pieces 1 target_suffix)
    list(GET pieces 2 id_suffix)
    set(helper "${target}_helper${target_suffix}")
    set(name "taomni_browser Helper${suffix}")
    if(diagnostic)
      add_executable(${helper} MACOSX_BUNDLE macos/diagnostic_helper.cc)
    else()
      add_executable(${helper} MACOSX_BUNDLE macos/helper.cc)
    endif()
    SET_EXECUTABLE_TARGET_PROPERTIES(${helper})
    target_compile_features(${helper} PRIVATE cxx_std_20)
    target_compile_definitions(${helper} PRIVATE CEF_API_VERSION=15800 CEF_USE_SANDBOX)
    if(diagnostic)
      target_compile_definitions(${helper} PRIVATE TAO_MAC_DIAGNOSTIC)
      if(TAO_POSIX_RELEASE)
        target_compile_definitions(${helper} PRIVATE TAO_MAC_SIGNED_RELEASE)
      endif()
    elseif(TAO_QA_RELAY_ONLY)
      target_compile_definitions(${helper} PRIVATE TAO_QA_RELAY_ONLY)
    elseif(TAO_QA_FAILURE_PROBES)
      target_compile_definitions(${helper} PRIVATE TAO_QA_FAILURE_PROBES)
    elseif(TAO_QA_MEDIA_SOURCE)
      target_compile_definitions(${helper} PRIVATE TAO_QA_MEDIA_SOURCE)
    endif()
    target_link_libraries(${helper} libcef_dll_wrapper ${CEF_STANDARD_LIBS} "-framework Security")
    set_target_properties(${helper} PROPERTIES OUTPUT_NAME "${name}"
      RUNTIME_OUTPUT_DIRECTORY "${out_dir}"
      MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/macos/helper.plist.in"
      MACOSX_BUNDLE_GUI_IDENTIFIER "${identifier}.helper${id_suffix}")
    add_dependencies(${target} ${helper})
    add_custom_command(TARGET ${target} POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E copy_directory
      "$<TARGET_BUNDLE_DIR:${helper}>" "${bundle}/Contents/Frameworks/${name}.app"
      VERBATIM)
  endforeach()
endfunction()

if(TAO_POSIX_RELEASE)
  set(BUNDLE_ID "com.taomni.browser")
else()
  set(BUNDLE_ID "com.taomni.app.qa.browserengine")
endif()
tao_browser_bundle(${CEF_TARGET} "${CEF_TARGET_OUT_DIR}" "${BUNDLE_ID}" FALSE)
tao_browser_bundle(browser_diagnostic "${CEF_TARGET_OUT_DIR}/diagnostic" "${BUNDLE_ID}.diagnostic" TRUE)
add_dependencies(${CEF_TARGET} browser_diagnostic)
